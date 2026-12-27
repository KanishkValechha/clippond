package app.clippond.keyboard.clips

import android.content.Context
import android.database.sqlite.SQLiteException
import android.util.Log
import androidx.core.content.edit
import app.clippond.keyboard.settings.KeepFor
import java.io.File
import java.security.MessageDigest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withContext

/**
 * What was copied, on this phone and on others. It stays in the app's private
 * storage, which is closed until the phone is first unlocked. Until then the
 * history is empty and takes nothing.
 */
class ClipHistory(
    private val context: Context,
    private val keepFor: () -> KeepFor,
    private val now: () -> Long = System::currentTimeMillis,
) {
    private val images by lazy { ClipImages(context.filesDir.resolve("clips")) }
    private var database: ClipDatabase? = null
    /** One at a time, in the order asked. */
    private val turns = Dispatchers.IO.limitedParallelism(1)

    /** Whoever adds a clip passes on what this was when it was copied, so that nothing comes after erasing. */
    @Volatile var timesErased = 0
        private set

    private val notes by lazy { context.getSharedPreferences("clips", Context.MODE_PRIVATE) }
    /** What was copied up to then was deleted, so it shouldn't be offered any more either. */
    var removedUntil: Long
        get() = if (context.isUnlocked()) notes.getLong(REMOVED, 0) else 0
        private set(time) = notes.edit { putLong(REMOVED, time) }
    /** What that was before the deletions that can still be undone. */
    private var removedBefore: Long? = null

    private val _changes = MutableStateFlow(0)
    /** Another number after each change, to read a list again. */
    val changes = _changes.asStateFlow()

    /** `marker` is the engine's id of a clip from another device. */
    suspend fun addText(text: String, html: String?, at: Long, marker: String? = null, erased: Int = timesErased) {
        if (text.isBlank() || text.length > MAX_TEXT) return
        val kind = if (isLink(text)) Kind.LINK else Kind.TEXT
        val hash = MessageDigest.getInstance("SHA-256").digest(text.encodeToByteArray())
        val styled = html?.takeIf { it.length <= MAX_TEXT }
        add(NewClip(hash, kind, text, styled, marker = marker, device = marker?.let { "" }, copiedAt = at), erased)
    }

    /** Copies the picture, which then belongs to the caller again. Throws an IOException if it is none. */
    suspend fun addImage(file: File, at: Long, marker: String? = null, erased: Int = timesErased) {
        if (!context.isUnlocked()) return
        val image = withContext(Dispatchers.IO) { images.prepare(file) }
        val clip = NewClip(
            image.hash, Kind.IMAGE, image = image, marker = marker, device = marker?.let { "" }, copiedAt = at,
        )
        add(clip, erased)
    }

    private suspend fun add(clip: NewClip, erased: Int) = change {
        if (timesErased != erased) {
            clip.image?.let(images::drop)
            return@change
        }
        clip.image?.let(images::take)
        add(clip)
        dropWhatIsTooMuch()
    }

    /** Which device the clip with this marker came from. */
    suspend fun cameFrom(marker: String, device: String) = change { cameFrom(marker, device) }

    suspend fun pin(id: Long, pinned: Boolean) = change { pin(id, pinned) }

    suspend fun pasted(id: Long) = change { pasted(id, now()) }

    /** Until `forgetDeleted`, `restore` brings it back. Both are for all that were deleted since. */
    suspend fun delete(clip: SavedClip) {
        if (removedBefore == null) removedBefore = removedUntil
        removedUntil = maxOf(removedUntil, clip.copiedAt)
        change { hide(clip.id, true) }
    }

    suspend fun restore(ids: List<Long>) {
        removedBefore?.let { removedUntil = it }
        removedBefore = null
        change { ids.forEach { hide(it, false) } }
    }

    suspend fun forgetDeleted() {
        removedBefore = null
        change { forgetAll(ClipDatabase.DELETED) }
    }

    suspend fun clear(keepPinned: Boolean) {
        if (!context.isUnlocked()) return
        removeUntilNow()
        change {
            timesErased++
            forgetAll(if (keepPinned) ClipDatabase.NOT_PINNED else "1")
        }
    }

    /** Nothing that is undone later may bring back an earlier time. */
    private fun removeUntilNow() {
        removedBefore = null
        removedUntil = now()
    }

    /** Forgets what is over its time. */
    suspend fun expire() = change { dropWhatIsTooMuch() }

    /** Newest first. Every word of `search` has to be in the text, in any case and with or without accents. */
    suspend fun page(filter: Filter, search: String, offset: Int, count: Int): List<SavedClip> =
        ask(emptyList()) { page(filter, search, offset, count) }

    suspend fun text(id: Long): FullText? = ask(null) { text(id) }

    suspend fun countPinned(): Int = ask(0) { countPinned() }

    /** As if there had never been one. */
    suspend fun eraseAll() {
        if (!context.isUnlocked()) return
        removeUntilNow()
        withContext(turns) {
            timesErased++
            database?.close()
            database = null
            context.deleteDatabase(ClipDatabase.NAME)
            images.deleteAll()
            context.outgoingPictures().deleteRecursively()
            _changes.update { it + 1 }
        }
    }

    private fun ClipDatabase.dropWhatIsTooMuch() {
        keepFor().hours?.let { forgetAll(ClipDatabase.olderThan(now() - it * 3_600_000)) }
        forgetAll(ClipDatabase.beyondCount(MAX_CLIPS))
        forgetAll(ClipDatabase.beyondBytes(MAX_IMAGE_BYTES))
    }

    private fun ClipDatabase.forgetAll(which: String) = forget(which).forEach(images::delete)

    private suspend fun change(what: ClipDatabase.() -> Unit) {
        ask(Unit, what)
        _changes.update { it + 1 }
    }

    /** A full disk must not take the keyboard down, so `otherwise` is the answer then. */
    private suspend fun <T> ask(otherwise: T, what: ClipDatabase.() -> T): T = withContext(turns) {
        if (!context.isUnlocked()) return@withContext otherwise
        try {
            open().what()
        } catch (e: SQLiteException) {
            Log.w("Clippond", "the clip history failed: ${e.javaClass.simpleName}")
            otherwise
        }
    }

    private fun open() = database ?: ClipDatabase(context, images).also {
        // The last process may have ended before it could.
        it.forgetAll(ClipDatabase.DELETED)
        images.deleteAllBut(it.images())
        database = it
    }

    companion object {
        /** A longer text isn't kept, only sent. Android reads rows of 2 MB at most. */
        const val MAX_TEXT = 500_000
        /** Pinned clips don't count for these two. */
        const val MAX_CLIPS = 5000
        const val MAX_IMAGE_BYTES = 200L shl 20
        private const val REMOVED = "removed until"
    }
}
