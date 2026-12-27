package app.clippond.keyboard.clips

import androidx.compose.runtime.Immutable
import app.clippond.clipboard.Picture
import java.io.File
import java.text.Normalizer

/** One clip as a list shows it. */
@Immutable
data class SavedClip(
    val id: Long,
    val kind: Kind,
    /** The first characters of a text. `ClipHistory.text` has all of it. */
    val start: String,
    val image: SavedImage?,
    /** The name of the device it came from. Null for this phone, and empty if the name isn't known. */
    val device: String?,
    val copiedAt: Long,
    val pinned: Boolean,
    val pastedAt: Long?,
)

enum class Kind { TEXT, LINK, IMAGE }

@Immutable
data class SavedImage(val file: File, val mime: String, val thumbnail: File, val width: Int, val height: Int) {
    val picture get() = Picture(file, mime)
}

/** What a list is limited to. */
enum class Filter { ALL, TEXT, LINKS, IMAGES, PINNED }

class FullText(val text: String, val html: String?)

/** Whether there is nothing in it but a web address. */
internal fun isLink(text: String): Boolean {
    val t = text.trim()
    val start = listOf("https://", "http://", "www.").firstOrNull { t.startsWith(it, ignoreCase = true) }
    return start != null && t.length > start.length && t.none(Char::isWhitespace)
}

private val ACCENTS = Regex("\\p{InCombiningDiacriticalMarks}+")

/** What a search compares, so that "cafe" finds "Café". */
internal fun folded(text: String): String =
    Normalizer.normalize(text.lowercase(), Normalizer.Form.NFD).replace(ACCENTS, "")
