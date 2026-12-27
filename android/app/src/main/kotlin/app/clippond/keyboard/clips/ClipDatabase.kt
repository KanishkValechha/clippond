package app.clippond.keyboard.clips

import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import androidx.core.database.sqlite.transaction

/** A clip on its way into the database. `from` is empty for a device whose name isn't known yet. */
internal class NewClip(
    val hash: ByteArray,
    val kind: Kind,
    val text: String? = null,
    val html: String? = null,
    val image: StoredImage? = null,
    /** The engine's id for a clip from another device. */
    val marker: String? = null,
    val device: String? = null,
    val copiedAt: Long,
)

/** The tables behind [ClipHistory], and every question about them. Knows nothing of files but their names. */
internal class ClipDatabase(context: Context, private val images: ClipImages) :
    SQLiteOpenHelper(context, NAME, null, VERSION) {

    override fun onConfigure(db: SQLiteDatabase) {
        // What was deleted should not stay readable in the file.
        db.rawQuery("PRAGMA secure_delete = ON", null).use(Cursor::moveToFirst)
    }

    /** The long columns come last, as SQLite then lists clips without reading them. */
    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL(
            """CREATE TABLE clips (
                id INTEGER PRIMARY KEY,
                hash BLOB NOT NULL UNIQUE,
                kind TEXT NOT NULL,
                copied_at INTEGER NOT NULL,
                pasted_at INTEGER,
                pinned INTEGER NOT NULL DEFAULT 0,
                deleted INTEGER NOT NULL DEFAULT 0,
                marker TEXT,
                device TEXT,
                image TEXT,
                mime TEXT,
                width INTEGER,
                height INTEGER,
                bytes INTEGER,
                text TEXT,
                folded TEXT,
                html TEXT
            )"""
        )
        db.execSQL("CREATE INDEX by_time ON clips (copied_at)")
    }

    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) = Unit

    /** The same content again moves to the top, and keeps its pin. */
    fun add(clip: NewClip) = writableDatabase.execSQL(
        """INSERT INTO clips (hash, kind, copied_at, marker, device, image, mime, width, height, bytes, text, folded, html)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT (hash) DO UPDATE SET
                copied_at = max(copied_at, excluded.copied_at), deleted = 0,
                marker = excluded.marker, device = excluded.device, html = excluded.html""",
        arrayOf<Any?>(
            clip.hash, clip.kind.name, clip.copiedAt, clip.marker, clip.device,
            clip.image?.name, clip.image?.mime, clip.image?.width, clip.image?.height, clip.image?.bytes,
            clip.text, clip.text?.let(::folded), clip.html,
        ),
    )

    fun cameFrom(marker: String, device: String) =
        change("marker = ?", marker) { put("device", device) }

    fun pin(id: Long, pinned: Boolean) = change("id = ?", id) { put("pinned", pinned) }

    fun pasted(id: Long, at: Long) = change("id = ?", id) { put("pasted_at", at) }

    fun hide(id: Long, hidden: Boolean) = change("id = ?", id) { put("deleted", hidden) }

    fun page(filter: Filter, search: String, offset: Int, count: Int): List<SavedClip> {
        val words = folded(search).split(' ').filter(String::isNotEmpty)
        val kept = when (filter) {
            Filter.ALL -> ""
            Filter.TEXT -> " AND kind = 'TEXT'"
            Filter.LINKS -> " AND kind = 'LINK'"
            Filter.IMAGES -> " AND kind = 'IMAGE'"
            Filter.PINNED -> " AND pinned"
        }
        return ask(
            """SELECT id, kind, substr(text, 1, $START), device, copied_at, pinned, pasted_at, image, mime, width, height
                FROM clips WHERE NOT deleted$kept${" AND instr(folded, ?)".repeat(words.size)}
                ORDER BY copied_at DESC, id DESC LIMIT $count OFFSET $offset""",
            *words.toTypedArray(),
            read = ::savedClip,
        )
    }

    private fun savedClip(c: Cursor) = SavedClip(
        id = c.getLong(0),
        kind = Kind.valueOf(c.getString(1)),
        start = c.getString(2).orEmpty(),
        device = c.getString(3),
        copiedAt = c.getLong(4),
        pinned = c.getInt(5) != 0,
        pastedAt = if (c.isNull(6)) null else c.getLong(6),
        image = c.getString(7)?.let {
            SavedImage(images.file(it), c.getString(8), images.thumbnail(it), c.getInt(9), c.getInt(10))
        },
    )

    fun text(id: Long): FullText? {
        // Each in a row of its own, as Android reads rows of 2 MB at most.
        val text = ask<String?>("SELECT text FROM clips WHERE id = $id") { it.getString(0) }.firstOrNull() ?: return null
        return FullText(text, ask<String?>("SELECT html FROM clips WHERE id = $id") { it.getString(0) }.firstOrNull())
    }

    fun countPinned(): Int = ask("SELECT count(*) FROM clips WHERE pinned AND NOT deleted") { it.getInt(0) }.first()

    fun images(): Set<String> =
        ask("SELECT image FROM clips WHERE image IS NOT NULL") { it.getString(0).orEmpty() }.toSet()

    /** Forgets clips for good, and gives the names of their images. */
    fun forget(which: String): List<String> {
        return writableDatabase.transaction {
            val gone = ask("SELECT image FROM clips WHERE image IS NOT NULL AND ($which)") { it.getString(0).orEmpty() }
            delete("clips", which, null)
            gone
        }
    }

    private fun change(where: String, which: Any, values: ContentValues.() -> Unit) {
        writableDatabase.update("clips", ContentValues().apply(values), where, arrayOf(which.toString()))
    }

    private fun <T> ask(question: String, vararg args: String, read: (Cursor) -> T): List<T> =
        writableDatabase.rawQuery(question, args).use { c -> buildList { while (c.moveToNext()) add(read(c)) } }

    companion object {
        const val NAME = "clips.db"
        private const val VERSION = 1
        /** So much of a text is in a list. */
        const val START = 300

        const val DELETED = "deleted"
        const val NOT_PINNED = "NOT pinned"
        fun olderThan(time: Long) = "NOT pinned AND copied_at < $time"
        fun beyondCount(count: Int) =
            "NOT pinned AND id NOT IN (SELECT id FROM clips WHERE NOT pinned ORDER BY copied_at DESC, id DESC LIMIT $count)"
        /** The newest images stay as long as they fit into so many bytes together. */
        fun beyondBytes(bytes: Long) = """id IN (
            SELECT id FROM (
                SELECT id, sum(bytes) OVER (ORDER BY copied_at DESC, id DESC) AS total
                FROM clips WHERE image IS NOT NULL AND NOT pinned
            ) WHERE total > $bytes)"""
    }
}
