package app.clippond.keyboard.keys

import android.content.res.Resources
import androidx.annotation.StringRes
import app.clippond.R
import app.clippond.keyboard.typing.Enter
import app.clippond.keyboard.typing.Field
import app.clippond.keyboard.typing.Shift

/** What stands on a key and what TalkBack says for it, as both depend on more than the key. */
class KeyNames(
    private val resources: Resources,
    private val language: Language,
    private val field: Field,
    private val shift: Shift,
) {
    fun shown(key: Key): String = when (val does = key.does) {
        is Does.Type -> if (shift == Shift.OFF) key.label else capital(key)
        is Does.Edit -> if (key.icon == 0) resources.getString(name(does.how)) else ""
        // On the pad with numbers it is only as wide as a digit.
        Does.Space -> if (key.look == Look.SPACE) language.ownName else "␣"
        Does.Enter -> field.enterLabel?.takeIf { it.length <= 6 }.orEmpty()
        else -> key.label
    }

    fun icon(key: Key): Int = when (key.does) {
        Does.Shift -> when (shift) {
            Shift.OFF -> R.drawable.ic_key_shift
            Shift.ON -> R.drawable.ic_key_shift_on
            Shift.LOCKED -> R.drawable.ic_key_shift_locked
        }
        Does.Enter -> if (shown(key).isNotEmpty()) 0 else when (field.enter) {
            Enter.NEW_LINE -> R.drawable.ic_key_enter
            Enter.GO -> R.drawable.ic_key_right
            Enter.SEARCH -> R.drawable.ic_key_search
            Enter.SEND -> R.drawable.ic_key_send
            Enter.NEXT -> R.drawable.ic_key_next
            Enter.PREVIOUS -> R.drawable.ic_key_previous
            Enter.DONE -> R.drawable.ic_key_done
        }
        else -> key.icon
    }

    fun spoken(key: Key): String = when (val does = key.does) {
        is Does.Type -> SIGNS[does.text]?.let(resources::getString) ?: if (shift == Shift.OFF) does.text else capital(key)
        is Does.Edit -> resources.getString(name(does.how))
        is Does.Show -> resources.getString(
            when (does.page) {
                Page.LETTERS -> R.string.key_letters
                Page.NUMBERS, Page.PHONE -> R.string.key_numbers
                Page.EDIT -> R.string.tool_edit
                else -> R.string.key_symbols
            },
        )
        Does.Space -> resources.getString(R.string.key_space, language.ownName)
        Does.Delete -> resources.getString(R.string.key_delete)
        Does.Emoji -> resources.getString(R.string.tool_emoji)
        Does.NextLanguage -> resources.getString(R.string.key_language)
        Does.Shift -> resources.getString(
            when (shift) {
                Shift.OFF -> R.string.key_shift
                Shift.ON -> R.string.key_shift_on
                Shift.LOCKED -> R.string.key_shift_locked
            },
        )
        Does.Enter -> field.enterLabel ?: resources.getString(
            when (field.enter) {
                Enter.NEW_LINE -> R.string.key_enter
                Enter.GO -> R.string.key_go
                Enter.SEARCH -> R.string.key_search
                Enter.SEND -> R.string.key_send
                Enter.NEXT -> R.string.key_next
                Enter.PREVIOUS -> R.string.key_previous
                Enter.DONE -> R.string.done
            },
        )
    }

    /** What a long press types, as shift has it. */
    fun choice(text: String) = if (shift != Shift.OFF && text.length == 1) upper(text) else text

    private fun capital(key: Key) = key.shifted ?: if (key.isLetter) upper(key.label) else key.label

    /** The capital of ß is rare, and "SS" is no single letter. */
    private fun upper(text: String) = if (text == "ß") "ẞ" else text.uppercase(language.locale)

    private companion object {
        val SIGNS = mapOf(
            "." to R.string.sign_stop, "," to R.string.sign_comma, "'" to R.string.sign_apostrophe,
            "\"" to R.string.sign_quote, ":" to R.string.sign_colon, ";" to R.string.sign_semicolon,
            "-" to R.string.sign_minus, "_" to R.string.sign_underscore, "!" to R.string.sign_exclamation,
            "?" to R.string.sign_question, "(" to R.string.sign_open, ")" to R.string.sign_close,
            "/" to R.string.sign_slash, "\\" to R.string.sign_backslash, "|" to R.string.sign_bar,
            "`" to R.string.sign_backtick, "^" to R.string.sign_caret, "~" to R.string.sign_tilde,
        )

        @StringRes
        fun name(how: EditKey) = when (how) {
            EditKey.LEFT -> R.string.edit_left
            EditKey.RIGHT -> R.string.edit_right
            EditKey.UP -> R.string.edit_up
            EditKey.DOWN -> R.string.edit_down
            EditKey.START -> R.string.edit_start
            EditKey.END -> R.string.edit_end
            EditKey.SELECT -> R.string.edit_select
            EditKey.SELECT_ALL -> R.string.edit_select_all
            EditKey.CUT -> R.string.edit_cut
            EditKey.COPY -> R.string.edit_copy
            EditKey.PASTE -> R.string.edit_paste
            EditKey.UNDO -> R.string.edit_undo
            EditKey.REDO -> R.string.edit_redo
        }
    }
}
