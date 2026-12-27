package app.clippond.keyboard.stickers

import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import androidx.core.graphics.scale
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.security.DigestInputStream
import java.security.MessageDigest

internal class TooLargeToAdd : IOException()
internal class NoRoom : IOException()

/** Turns pictures, which may come from anywhere, into files for the store. */
internal class StickerFiles(private val temporary: File, private val folder: File) {
    /** Takes no more than anybody would send. */
    fun copy(from: InputStream): File = temporaryFile { file ->
        from.use { input ->
            file.outputStream().use { output ->
                val buffer = ByteArray(1 shl 16)
                var left = MOST_SOURCE
                while (true) {
                    val n = input.read(buffer)
                    if (n < 0) break
                    left -= n
                    if (left < 0) throw TooLargeToAdd()
                    output.write(buffer, 0, n)
                }
            }
        }
    }

    /** A moving picture stays as it is. Any other becomes a small WebP. */
    fun toSticker(source: File): File {
        val kind = movingKind(source) ?: return write(decodeStill(source, SIDE))
        if (source.length() > MOST_MOVING) throw TooLargeToAdd()
        checkMoving(source)
        return keep(source, kind)
    }

    fun write(picture: Bitmap): File {
        val small = picture.within(SIDE)
        val file = temporaryFile { file ->
            val done = file.outputStream().use { small.compress(Bitmap.CompressFormat.WEBP_LOSSY, 90, it) }
            if (!done) throw NoRoom()
        }
        try {
            return keep(file, Kind.WEBP)
        } finally {
            file.delete()
        }
    }

    private fun keep(file: File, kind: Kind): File {
        val kept = folder.resolve("${contentName(file)}.${kind.ending}")
        if (kept.exists()) return kept
        val copy = File.createTempFile("new", ".tmp", folder)
        try {
            file.copyTo(copy, overwrite = true)
            if (!copy.renameTo(kept)) throw NoRoom()
        } catch (_: IOException) {
            throw NoRoom()
        } finally {
            copy.delete()
        }
        return kept
    }

    private fun temporaryFile(fill: (File) -> Unit): File {
        val file = File.createTempFile("sticker", null, temporary)
        var done = false
        try {
            fill(file)
            done = true
            return file
        } finally {
            if (!done) file.delete()
        }
    }

    companion object {
        /** The size that chats use for stickers. */
        const val SIDE = 512
        private const val MOST_SOURCE = 50L shl 20

        /** Chats refuse much larger ones, and the panel plays several at once. */
        private const val MOST_MOVING = 10L shl 20
    }
}

/** The app that has it can answer with any error at all. */
internal fun Context.openPicture(uri: Uri): InputStream = try {
    contentResolver.openInputStream(uri)
} catch (e: RuntimeException) {
    throw IOException(e)
} ?: throw IOException("nothing there")

private const val MOST_PIXELS = 100_000_000L
private const val MOST_MOVING_PIXELS = 4_000_000L

/** Whether it is a GIF or an animated WebP, by its first bytes. What it is called says nothing. */
internal fun movingKind(file: File): Kind? {
    val head = file.inputStream().use { it.readNBytes(21) }
    fun says(text: String, at: Int) = head.size >= at + text.length && String(head, at, text.length, Charsets.US_ASCII) == text
    return when {
        says("GIF8", 0) -> Kind.GIF
        // The extended header has one bit for this.
        says("RIFF", 0) && says("WEBPVP8X", 8) && head.size > 20 && head[20].toInt() and 2 != 0 -> Kind.WEBP
        else -> null
    }
}

/** The size is known before anything is decoded, so a tiny file can't fill the memory. */
internal fun decodeStill(file: File, side: Int): Bitmap = decoding {
    ImageDecoder.decodeBitmap(ImageDecoder.createSource(file)) { decoder, info, _ ->
        val (width, height) = info.size.width to info.size.height
        if (width.toLong() * height > MOST_PIXELS) throw TooLarge()
        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        val scale = side / maxOf(width, height).toFloat()
        if (scale < 1) {
            decoder.setTargetSize((width * scale).toInt().coerceAtLeast(1), (height * scale).toInt().coerceAtLeast(1))
        }
    }
}

private fun checkMoving(file: File) {
    decoding {
        ImageDecoder.decodeDrawable(ImageDecoder.createSource(file)) { decoder, info, _ ->
            if (info.size.width.toLong() * info.size.height > MOST_MOVING_PIXELS) throw TooLarge()
            decoder.setTargetSampleSize(8)
        }
    }
}

/** A listener of the decoder can't throw an IOException. */
private class TooLarge : RuntimeException()

private fun <T> decoding(decode: () -> T): T = try {
    decode()
} catch (_: TooLarge) {
    throw TooLargeToAdd()
} catch (e: RuntimeException) {
    throw IOException(e)
}

private fun Bitmap.within(side: Int): Bitmap {
    val smaller = side / maxOf(width, height).toFloat()
    if (smaller >= 1) return this
    return scale((width * smaller).toInt().coerceAtLeast(1), (height * smaller).toInt().coerceAtLeast(1))
}

private fun contentName(file: File): String {
    val digest = MessageDigest.getInstance("SHA-256")
    DigestInputStream(file.inputStream(), digest).use { it.copyTo(OutputStream.nullOutputStream()) }
    return digest.digest().take(16).joinToString("") { "%02x".format(it) }
}
