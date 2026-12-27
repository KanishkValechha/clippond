package app.clippond.keyboard.clips

import android.content.ClipDescription
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import androidx.core.graphics.createBitmap
import androidx.core.view.inputmethod.EditorInfoCompat
import androidx.core.view.inputmethod.InputConnectionCompat
import androidx.core.view.inputmethod.InputContentInfoCompat
import app.clippond.clipboard.Picture
import app.clippond.clipboard.readPicture
import app.clippond.clipboard.uriOf
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Puts a picture into the text field of an app, as a type that it takes. False if it
 * takes none, or refused. Call on the main thread.
 */
suspend fun insertPicture(
    context: Context,
    connection: InputConnection,
    editorInfo: EditorInfo,
    file: File,
    mime: String,
): Boolean {
    val type = typeFor(mime, EditorInfoCompat.getContentMimeTypes(editorInfo).asList()) ?: return false
    val picture = withContext(Dispatchers.IO) {
        try {
            context.outgoing(file, mime, type)
        } catch (_: IOException) {
            null
        }
    } ?: return false
    val content = InputContentInfoCompat(
        context.uriOf(picture.file),
        ClipDescription("", arrayOf(picture.mime)),
        null,
    )
    val mayRead = InputConnectionCompat.INPUT_CONTENT_GRANT_READ_URI_PERMISSION
    return InputConnectionCompat.commitContent(connection, editorInfo, content, mayRead, null)
}

/** The picture's own type if the field takes that, or else one we can make of it. */
internal fun typeFor(mime: String, taken: List<String>): String? =
    (listOf(mime) + ENCODERS.keys).firstOrNull { type -> taken.any { ClipDescription.compareMimeTypes(type, it) } }

private val ENCODERS = mapOf(
    "image/png" to Bitmap.CompressFormat.PNG,
    "image/webp" to Bitmap.CompressFormat.WEBP_LOSSLESS,
    "image/jpeg" to Bitmap.CompressFormat.JPEG,
)

/** Pictures that other apps may read, each a copy, as they may do so long after the clip is deleted. */
internal fun Context.outgoingPictures(): File = cacheDir.resolve("inserted")

internal fun Context.outgoing(file: File, mime: String, type: String = mime): Picture {
    val folder = outgoingPictures().apply { mkdirs() }
    folder.listFiles().orEmpty().sortedByDescending(File::lastModified).drop(KEPT - 1).forEach(File::delete)
    val copy = File.createTempFile("image", ending(type), folder)
    if (type == mime) {
        file.copyTo(copy, overwrite = true)
    } else {
        val bitmap = readPicture(file)
        val encoded = if (type == "image/jpeg") bitmap.onWhite() else bitmap
        val done = copy.outputStream().use { encoded.compress(ENCODERS.getValue(type), 92, it) }
        if (!done) throw IOException("no room for the picture")
    }
    return Picture(copy, type)
}

/** A JPEG can't be transparent, and would turn black there. */
private fun Bitmap.onWhite(): Bitmap {
    if (!hasAlpha()) return this
    val whole = createBitmap(width, height)
    Canvas(whole).apply {
        drawColor(Color.WHITE)
        drawBitmap(this@onWhite, 0f, 0f, null)
    }
    recycle()
    return whole
}

/** So many of them stay. */
private const val KEPT = 5
