package app.clippond.keyboard.bar

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import app.clippond.R
import app.clippond.clipboard.PhoneClipboard
import app.clippond.clipboard.items
import app.clippond.clipboard.toCopied
import app.clippond.keyboard.clips.insertPicture
import app.clippond.keyboard.clips.insertText
import java.io.File
import java.io.IOException
import kotlin.time.Duration.Companion.minutes
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

enum class Pasted {
    DONE,
    /** The field takes no pictures. */
    NOT_HERE,
    /** The other app no longer lets us read it, or there is no room. */
    FAILED,
}

/** Offers what was copied a moment ago, as it is most likely what the user wants to put here. */
class JustCopied(private val context: Context, private val removedUntil: () -> Long) {
    private val manager = context.getSystemService(ClipboardManager::class.java)
    /** What the bar shows. That is what gets pasted, whatever was copied since. */
    private var offered: ClipData? = null
    /** When the clip was copied that was pasted already. */
    private var pasted = 0L

    /** What to show for it, or null if there is nothing new. */
    fun look(): String? {
        // Once, as another clip may come at any time, and that one may be sensitive.
        val clip = manager.primaryClip
        val text = clip?.let(::label)
        offered = clip.takeIf { text != null }
        return text
    }

    /** Nobody sees it any more. */
    fun forget() {
        offered = null
    }

    private fun label(clip: ClipData): String? {
        val about = clip.description
        val age = System.currentTimeMillis() - about.timestamp
        if (about.timestamp == pasted || about.timestamp <= removedUntil() || age !in 0..RECENT) return null
        if (PhoneClipboard.isSensitive(about)) return null
        if (about.isPicture()) return context.getString(R.string.bar_copied_image)
        val text = clip.items().firstNotNullOfOrNull { it.text } ?: return null
        return text.take(SHOWN).toString().replace(SPACES, " ").trim().ifEmpty { null }
    }

    suspend fun paste(connection: InputConnection, field: EditorInfo): Pasted {
        val clip = offered ?: return Pasted.FAILED
        val copied = try {
            withContext(Dispatchers.IO) { clip.toCopied(context) }
        } catch (_: IOException) {
            null
        } catch (_: RuntimeException) {
            // Whatever the other app or Android threw at us
            null
        } ?: return Pasted.FAILED
        val image = copied.image?.let(::File)
        val text = copied.text
        val done = when {
            image != null -> try {
                if (insertPicture(context, connection, field, image, mimeOf(clip.description))) Pasted.DONE else Pasted.NOT_HERE
            } finally {
                image.delete()
            }
            text != null && insertText(connection, text) -> Pasted.DONE
            else -> Pasted.FAILED
        }
        if (done == Pasted.DONE) pasted = clip.description.timestamp
        return done
    }

    private fun mimeOf(about: ClipDescription): String =
        about.filterMimeTypes("image/*")?.firstOrNull { '*' !in it } ?: "image/png"

    private fun ClipDescription.isPicture() = hasMimeType("image/*")

    private companion object {
        val RECENT = 3.minutes.inWholeMilliseconds
        const val SHOWN = 60
        val SPACES = Regex("\\s+")
    }
}
