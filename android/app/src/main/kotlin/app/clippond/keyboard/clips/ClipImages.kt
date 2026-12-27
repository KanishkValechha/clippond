package app.clippond.keyboard.clips

import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.util.Size
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption.REPLACE_EXISTING
import java.security.DigestInputStream
import java.security.MessageDigest
import kotlin.math.max

/** An image as the database remembers it. `original` and `small` are still outside the folder. */
internal class StoredImage(
    val original: File,
    val small: File,
    val hash: ByteArray,
    val name: String,
    val mime: String,
    val width: Int,
    val height: Int,
    val bytes: Long,
)

/** The images of the history, each beside a small one for the list. They are named after their content. */
internal class ClipImages(private val folder: File) {
    fun file(name: String) = folder.resolve(name)
    fun thumbnail(name: String) = folder.resolve("$name.small")

    /**
     * Copies a picture as it is, so that a GIF still moves. This takes a moment, and
     * `take` is quick. Throws an IOException if it is none, or can't be kept.
     */
    fun prepare(picture: File): StoredImage {
        val hash = hashOf(picture)
        val seen = look(picture)
        val copy = File.createTempFile("clip", null)
        val small = File.createTempFile("clip", null)
        try {
            small.outputStream().use {
                if (!seen.small.compress(Bitmap.CompressFormat.WEBP_LOSSY, 80, it)) throw IOException("no room")
            }
            Files.copy(picture.toPath(), copy.toPath(), REPLACE_EXISTING)
        } catch (e: IOException) {
            copy.delete()
            small.delete()
            throw e
        } finally {
            seen.small.recycle()
        }
        val name = hash.toHexString() + ending(seen.mime)
        return StoredImage(copy, small, hash, name, seen.mime, seen.size.width, seen.size.height, picture.length())
    }

    fun take(image: StoredImage) {
        folder.mkdirs()
        Files.move(image.original.toPath(), file(image.name).toPath(), REPLACE_EXISTING)
        Files.move(image.small.toPath(), thumbnail(image.name).toPath(), REPLACE_EXISTING)
    }

    /** In place of `take`. */
    fun drop(image: StoredImage) {
        image.original.delete()
        image.small.delete()
    }

    fun delete(name: String) {
        file(name).delete()
        thumbnail(name).delete()
    }

    /** What is left of an image if the process ended while it was added or deleted. */
    fun deleteAllBut(names: Set<String>) {
        val keep = names + names.map { thumbnail(it).name }
        folder.listFiles().orEmpty().filter { it.name !in keep }.forEach(File::delete)
    }

    fun deleteAll() {
        folder.deleteRecursively()
    }

    private class Seen(val small: Bitmap, val mime: String, val size: Size)

    private fun look(picture: File): Seen {
        var mime = ""
        var size = Size(0, 0)
        val small = ImageDecoder.decodeBitmap(ImageDecoder.createSource(picture)) { decoder, info, _ ->
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            mime = info.mimeType
            size = info.size
            val scale = SMALL / max(size.width, size.height).toFloat()
            if (scale < 1) {
                decoder.setTargetSize(max(1, (size.width * scale).toInt()), max(1, (size.height * scale).toInt()))
            }
        }
        return Seen(small, mime, size)
    }

    private fun hashOf(file: File): ByteArray {
        val digest = MessageDigest.getInstance("SHA-256")
        DigestInputStream(file.inputStream(), digest).use { input ->
            val buffer = ByteArray(1 shl 16)
            while (input.read(buffer) >= 0) {
                // The digest has it now.
            }
        }
        return digest.digest()
    }

    private companion object {
        /** The longer side of a thumbnail, in pixels. Sharp enough for half of a phone. */
        const val SMALL = 512f
    }
}

/** Other apps judge a file by its ending. */
internal fun ending(mime: String) = when (mime) {
    "image/jpeg" -> ".jpg"
    else -> "." + mime.substringAfter('/').filter(Char::isLetterOrDigit)
}
