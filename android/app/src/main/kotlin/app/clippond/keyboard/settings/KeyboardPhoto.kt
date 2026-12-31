package app.clippond.keyboard.settings

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.net.Uri
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The user's own picture behind the keys. The keyboard needs it before the first unlock too. */
class KeyboardPhoto(private val context: Context) {
    val file: File = context.createDeviceProtectedStorageContext().filesDir.resolve("keyboard-photo")

    /** Keeps a smaller copy. False if it can't be read or saved, and then the old one stays. */
    suspend fun take(photo: Uri): Boolean = withContext(Dispatchers.IO) {
        val new = file.resolveSibling("${file.name}.new")
        try {
            val bitmap = readSmall(photo)
            new.outputStream().use { bitmap.compress(Bitmap.CompressFormat.JPEG, 85, it) } && new.renameTo(file)
        } catch (_: IOException) {
            false
        } catch (_: SecurityException) {
            false
        } finally {
            new.delete()
        }
    }

    /** Null if there is none. */
    fun read(): Bitmap? = if (file.exists()) BitmapFactory.decodeFile(file.path) else null

    fun remove() {
        file.delete()
    }

    private fun readSmall(photo: Uri): Bitmap {
        val source = ImageDecoder.createSource(context.contentResolver, photo)
        return ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            val shrink = maxOf(info.size.width, info.size.height, LONGEST_SIDE).toFloat() / LONGEST_SIDE
            decoder.setTargetSize(
                (info.size.width / shrink).toInt().coerceAtLeast(1),
                (info.size.height / shrink).toInt().coerceAtLeast(1),
            )
            // A picture in graphics memory can't be compressed.
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }
    }

    private companion object {
        /** Enough for the width of a phone. */
        const val LONGEST_SIDE = 1600
    }
}
