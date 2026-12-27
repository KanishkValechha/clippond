package app.clippond.keyboard.stickers

import android.app.Application
import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import app.clippond.keyboard.clips.isUnlocked
import java.io.File
import java.io.IOException
import java.io.InputStream
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * The stickers and GIFs, all in private storage. A file is named after its content, so
 * the same picture is never there twice, and the index says when each was used last.
 */
class StickerStore internal constructor(
    private val context: Application,
    private val scope: CoroutineScope,
    private val now: () -> Long = System::currentTimeMillis,
) {
    private val folder = context.filesDir.resolve("stickers")
    private val index = folder.resolve("index")

    /** A deleted one stays here for as long as that can be undone. */
    private val bin = folder.resolve("deleted")

    /** One change at a time, off the main thread. */
    private val worker = Dispatchers.IO.limitedParallelism(1)

    private val _all = MutableStateFlow(emptyList<Sticker>())

    /** The favourites come first, and then those used last. */
    val all = _all.asStateFlow()

    /** Does nothing before the phone is first unlocked. Call it again whenever the panel opens. */
    suspend fun load() = withContext(worker) {
        if (_all.value.isNotEmpty() || !context.isUnlocked()) return@withContext
        bin.deleteRecursively()
        val known = readIndex()
        _all.value = folder.listFiles().orEmpty()
            .filter { file -> Kind.entries.any { it.ending == file.extension } }
            .map { known[it.name] ?: Sticker(it, it.lastModified()) }
            .inOrder()
    }

    /** A picture from another app. */
    suspend fun add(uri: Uri): Added = add { context.openPicture(uri) }

    /** A picture of ours, such as one from the clipboard history. The file stays as it is. */
    suspend fun add(file: File): Added = add { file.inputStream() }

    /** What came out of the editor. */
    suspend fun add(picture: Bitmap): Added = adding { it.write(picture) }

    internal suspend fun add(open: () -> InputStream): Added = adding { files ->
        val source = files.copy(open())
        try {
            files.toSticker(source)
        } finally {
            source.delete()
        }
    }

    private suspend fun adding(make: (StickerFiles) -> File): Added {
        load()
        return withContext(worker) {
            if (!context.isUnlocked() || !hasRoom()) return@withContext Added.NO_ROOM
            try {
                folder.mkdirs()
                val file = make(StickerFiles(context.cacheDir, folder))
                val before = _all.value.firstOrNull { it.file == file }
                replace(file, Sticker(file, now(), before?.favourite == true))
                Added.YES
            } catch (_: TooLargeToAdd) {
                Added.TOO_LARGE
            } catch (_: NoRoom) {
                Added.NO_ROOM
            } catch (_: IOException) {
                Added.NO_PICTURE
            }
        }
    }

    private fun hasRoom() = _all.value.size < MOST && _all.value.sumOf { it.file.length() } < MOST_BYTES

    fun used(sticker: Sticker) = change(sticker) { it.copy(used = now()) }

    fun setFavourite(sticker: Sticker, favourite: Boolean) = change(sticker) { it.copy(favourite = favourite) }

    /** It can be brought back until the next one is deleted. */
    fun delete(sticker: Sticker) {
        scope.launch(worker) {
            bin.deleteRecursively()
            bin.mkdirs()
            sticker.file.renameTo(bin.resolve(sticker.file.name))
            replace(sticker.file, null)
        }
    }

    fun bringBack(sticker: Sticker) {
        scope.launch(worker) {
            if (bin.resolve(sticker.file.name).renameTo(sticker.file)) replace(sticker.file, sticker)
        }
    }

    private fun change(sticker: Sticker, how: (Sticker) -> Sticker) {
        scope.launch(worker) {
            _all.value.firstOrNull { it.file == sticker.file }?.let { replace(it.file, how(it)) }
        }
    }

    private fun replace(file: File, with: Sticker?) {
        _all.value = (_all.value.filter { it.file != file } + listOfNotNull(with)).inOrder()
        val text = _all.value.joinToString("") { "${it.file.name}\t${it.used}\t${it.favourite}\n" }
        try {
            // A name of its own first, so that a crash never leaves half of it.
            val fresh = folder.resolve("index.new")
            fresh.writeText(text)
            fresh.renameTo(index)
        } catch (_: IOException) {
            // Without it, only the order and the favourites are lost.
        }
    }

    private fun readIndex(): Map<String, Sticker> = try {
        index.readLines().mapNotNull { line ->
            val (name, used, favourite) = line.split('\t').takeIf { it.size == 3 } ?: return@mapNotNull null
            name to Sticker(folder.resolve(name), used.toLongOrNull() ?: 0, favourite == "true")
        }.toMap()
    } catch (_: IOException) {
        emptyMap()
    }

    private fun List<Sticker>.inOrder() = sortedWith(compareByDescending(Sticker::favourite).thenByDescending(Sticker::used))

    companion object {
        const val MOST = 500
        private const val MOST_BYTES = 250L shl 20

        @Volatile private var only: StickerStore? = null

        /** The keyboard and the activity that adds stickers share it. */
        fun of(context: Context): StickerStore = only ?: synchronized(this) {
            only ?: StickerStore(context.applicationContext as Application, CoroutineScope(SupervisorJob())).also { only = it }
        }
    }
}
