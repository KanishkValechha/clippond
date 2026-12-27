package app.clippond.keyboard.clips

import android.view.inputmethod.InputConnection
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/** Three bytes a letter at most, so that a part is far from the 1 MB that Android passes on at once. */
private const val PART = 20_000

/** Types a text of any length. False if the app went away meanwhile. */
suspend fun insertText(connection: InputConnection, text: String): Boolean {
    if (text.length <= PART) return connection.commitText(text, 1)
    // The keys stay alive meanwhile. An input connection may be used on any thread.
    return withContext(Dispatchers.Default) {
        connection.beginBatchEdit()
        try {
            for (part in parts(text)) {
                if (!connection.commitText(part, 1)) return@withContext false
                // This waits until the app has taken the part, so that they don't pile up.
                if (connection.getTextBeforeCursor(1, 0) == null) delay(50)
            }
            true
        } finally {
            connection.endBatchEdit()
        }
    }
}

/** Never cuts a character in two. */
internal fun parts(text: String, size: Int = PART): Sequence<String> = sequence {
    var from = 0
    while (from < text.length) {
        var to = minOf(from + size, text.length)
        if (to < text.length && text[to - 1].isHighSurrogate()) to--
        yield(text.substring(from, to))
        from = to
    }
}
