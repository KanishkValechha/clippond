package app.clippond.keyboard.emoji

import android.content.Context
import android.graphics.Paint
import android.os.Build
import androidx.core.content.edit

/**
 * Finds out which emoji this phone can draw. The rest would be empty boxes. Asking for
 * all takes a while, so the answer is kept until Android or its emoji font is updated.
 */
internal class EmojiFont(context: Context, private val canDraw: (String) -> Boolean = Paint()::hasGlyph) {
    // Nothing private, and needed before the phone is first unlocked.
    private val prefs = context.createDeviceProtectedStorageContext()
        .getSharedPreferences("emoji font", Context.MODE_PRIVATE)

    fun drawable(list: EmojiList): List<Emoji> {
        // The font can also be updated alone, and then it has emoji it didn't have before.
        val version = "${Build.FINGERPRINT} ${list.emoji.size} ${list.newest.map(canDraw)}"
        val known = prefs.getString(KNOWN, null)
            ?.takeIf { it.length == list.emoji.size && prefs.getString(VERSION, null) == version }
        val forms = known ?: buildString { list.emoji.forEach { append(formsOf(it)) } }.also {
            prefs.edit { putString(VERSION, version).putString(KNOWN, it) }
        }
        return list.emoji.mapIndexedNotNull { i, emoji -> emoji.takeOnly(forms[i]) }
    }

    /** How many skin tones it can have, or that it is missing. */
    private fun formsOf(emoji: Emoji): Char = when {
        !canDraw(emoji.text) -> MISSING
        emoji.one == null || !canDraw(emoji.inTone(1)) -> '0'
        emoji.two == null || !canDraw(emoji.forms()[2]) -> '1'
        else -> '2'
    }

    private fun Emoji.takeOnly(forms: Char) = when (forms) {
        MISSING -> null
        '0' -> if (one == null) this else Emoji(index, text, group)
        '1' -> if (two == null) this else Emoji(index, text, group, one)
        else -> this
    }

    private companion object {
        const val VERSION = "version"
        const val KNOWN = "known"
        const val MISSING = '-'
    }
}
