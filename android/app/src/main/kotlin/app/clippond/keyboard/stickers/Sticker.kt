package app.clippond.keyboard.stickers

import androidx.compose.runtime.Immutable
import java.io.File

/** A sticker or GIF on this phone. `used` says when it last was. */
@Immutable
data class Sticker(val file: File, val used: Long, val favourite: Boolean = false) {
    val isGif get() = file.extension == Kind.GIF.ending
    val mime get() = if (isGif) Kind.GIF.mime else Kind.WEBP.mime
}

internal enum class Kind(val ending: String, val mime: String) {
    GIF("gif", "image/gif"),
    WEBP("webp", "image/webp"),
}

/** What became of a picture that should be added. */
enum class Added { YES, NO_PICTURE, TOO_LARGE, NO_ROOM }
