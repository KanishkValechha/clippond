package app.clippond.clipboard

import android.content.ClipData
import android.content.Context
import android.graphics.ImageDecoder
import android.net.Uri
import app.clippond.rust.Copied
import java.io.File

fun copiedText(text: String?, html: String? = null) = copied(text = text, html = html)

/** An image that another app lets us read. Call while that permission lasts, and `readyToSend` later. */
fun copiedImage(context: Context, uri: Uri, marker: String? = null): Copied {
    // With any other scheme, an app could have us read our own files.
    val picture = if (uri.scheme == "content") context.contentResolver.openInputStream(uri) else null
    return picture?.use { copied(image = ImageFiles(context).take(it).path, marker = marker) } ?: copied(other = true)
}

/** With its image as a PNG, which takes a second for a large photo. */
fun Copied.readyToSend(context: Context): Copied {
    val picture = image ?: return this
    return try {
        copy(image = ImageFiles(context).toPng(File(picture)).path)
    } catch (_: ImageDecoder.DecodeException) {
        copied(other = true)
    }
}

/** Null if there is nothing in it. */
fun ClipData.toCopied(context: Context): Copied? {
    val image = items().firstNotNullOfOrNull { item -> item.uri?.takeIf { isImage(context, it) } }
    return when {
        PhoneClipboard.isSensitive(description) -> copied(sensitive = true, marker = marker())
        image != null -> copiedImage(context, image, marker())
        else -> words()
    }
}

private fun ClipData.words(): Copied? {
    val items = items()
    val text = items.mapNotNull { it.text?.toString() }.joinToString("\n")
    return when {
        text.isNotEmpty() -> copied(text, items.singleOrNull()?.htmlText, marker = marker())
        items.any { it.uri != null } -> copied(other = true)
        else -> null
    }
}

private fun ClipData.items() = List(itemCount, ::getItemAt)

private fun ClipData.marker() = description.extras?.getString(PhoneClipboard.EXTRA_ID)

private fun ClipData.isImage(context: Context, uri: Uri) =
    description.hasMimeType("image/*") || context.contentResolver.getType(uri)?.startsWith("image/") == true

private fun copied(
    text: String? = null,
    html: String? = null,
    image: String? = null,
    other: Boolean = false,
    sensitive: Boolean = false,
    marker: String? = null,
) = Copied(text, html, image, other, sensitive, marker)
