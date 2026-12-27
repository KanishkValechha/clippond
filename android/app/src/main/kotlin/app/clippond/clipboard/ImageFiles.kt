package app.clippond.clipboard

import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import kotlin.math.ceil
import kotlin.math.sqrt

class TooLarge : IOException()

/** A photo with more is made smaller, or it would not fit into memory, nor as a PNG into the engine. */
private const val MAX_PIXELS = 16e6

/** To write it as another type. */
fun readPicture(file: File): Bitmap = ImageDecoder.decodeBitmap(ImageDecoder.createSource(file)) { decoder, info, _ ->
    decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
    val pixels = info.size.width.toLong() * info.size.height
    if (pixels > MAX_PIXELS) decoder.setTargetSampleSize(ceil(sqrt(pixels / MAX_PIXELS)).toInt())
}

/** Turns any picture into the PNG file that every device can paste. */
class ImageFiles(context: Context) {
    private val folder = context.cacheDir.resolve("sending").apply { mkdirs() }

    /** Quick, so that the app it comes from can go on. */
    fun take(picture: InputStream): File = newFile().filledBy { file ->
        file.outputStream().use { picture.copyAtMost(MAX_BYTES, it) }
    }

    /** The same picture as a PNG. The original is gone afterwards. */
    fun toPng(original: File): File {
        if (isPng(original)) return original
        try {
            return newFile().filledBy { convert(original, it) }
        } finally {
            original.delete()
        }
    }

    /** What was being sent when the last process of ours ended. */
    fun deleteOlderThan(time: Long) {
        folder.listFiles().orEmpty().filter { it.lastModified() < time }.forEach(File::delete)
    }

    private fun newFile() = File.createTempFile("clip", ".png", folder)

    private fun File.filledBy(fill: (File) -> Unit): File {
        var done = false
        try {
            fill(this)
            done = true
            return this
        } finally {
            if (!done) delete()
        }
    }

    private fun InputStream.copyAtMost(limit: Long, to: OutputStream) {
        val buffer = ByteArray(1 shl 16)
        var left = limit
        while (true) {
            val n = read(buffer)
            if (n < 0) return
            left -= n
            if (left < 0) throw TooLarge()
            to.write(buffer, 0, n)
        }
    }

    private fun isPng(file: File) = file.inputStream().use { it.readNBytes(SIGNATURE.size) }.contentEquals(SIGNATURE)

    private fun convert(from: File, to: File) {
        val bitmap = readPicture(from)
        val done = to.outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        bitmap.recycle()
        if (!done) throw IOException("no room for the picture")
    }

    private companion object {
        val SIGNATURE = byteArrayOf(0x89.toByte(), 'P'.code.toByte(), 'N'.code.toByte(), 'G'.code.toByte())
        /** The engine takes 50 MB. */
        const val MAX_BYTES = 50L shl 20
    }
}
