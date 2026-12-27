package app.clippond.keyboard.typing

import android.text.InputType
import android.view.inputmethod.EditorInfo

/** What the enter key does in a field. */
enum class Enter { NEW_LINE, GO, SEARCH, SEND, NEXT, PREVIOUS, DONE }

enum class FieldKind { TEXT, EMAIL, WEB, PASSWORD, NUMBER, PHONE }

/** What the text field that has the focus wants, worked out once from what its app says. */
data class Field(
    val kind: FieldKind = FieldKind.TEXT,
    val enter: Enter = Enter.NEW_LINE,
    /** The app's own word for the enter key. */
    val enterLabel: String? = null,
    /** Show words while typing. */
    val suggests: Boolean = true,
    /** Change what was typed. */
    val corrects: Boolean = true,
    /** Remember what was typed. */
    val learns: Boolean = true,
    /** Something like a terminal, which wants keys and not text. */
    val keysOnly: Boolean = false,
    /** Which letters become capitals, as in `InputType`. */
    val capitals: Int = 0,
    val inputType: Int = 0,
    val signed: Boolean = false,
    val decimal: Boolean = false,
    /** The app asks to keep nothing of what is done here. */
    val private: Boolean = false,
    val isPin: Boolean = false,
) {
    /** Sentences, and not an address or a number. */
    val isProse get() = kind == FieldKind.TEXT && !keysOnly
    val isPassword get() = kind == FieldKind.PASSWORD || isPin

    companion object {
        fun of(info: EditorInfo): Field {
            // Google's Contacts says that it wants a name, but not that this is text.
            val type = if (info.inputType and InputType.TYPE_MASK_CLASS == 0 && info.inputType != InputType.TYPE_NULL)
                info.inputType or InputType.TYPE_CLASS_TEXT
            else info.inputType
            val kind = kind(type)
            val flags = if (type and InputType.TYPE_MASK_CLASS == InputType.TYPE_CLASS_TEXT) type else 0
            val variation = type and InputType.TYPE_MASK_VARIATION
            val plain = kind == FieldKind.TEXT && flags != 0 && flags and InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS == 0
            val names = variation == InputType.TYPE_TEXT_VARIATION_PERSON_NAME ||
                variation == InputType.TYPE_TEXT_VARIATION_FILTER
            val private = info.imeOptions and EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING != 0
            val pin = kind == FieldKind.NUMBER && variation == InputType.TYPE_NUMBER_VARIATION_PASSWORD
            return Field(
                kind = kind,
                enter = enter(info),
                enterLabel = info.actionLabel?.toString()?.takeIf { it.isNotBlank() },
                suggests = plain,
                corrects = plain && !names && flags and InputType.TYPE_TEXT_FLAG_AUTO_COMPLETE == 0,
                learns = plain && !private,
                keysOnly = type == InputType.TYPE_NULL,
                capitals = flags and CAPITALS,
                inputType = type,
                signed = type and InputType.TYPE_NUMBER_FLAG_SIGNED != 0,
                decimal = type and InputType.TYPE_NUMBER_FLAG_DECIMAL != 0,
                private = private || kind == FieldKind.PASSWORD || pin,
                isPin = pin,
            )
        }

        private fun kind(type: Int): FieldKind {
            val variation = type and InputType.TYPE_MASK_VARIATION
            return when (type and InputType.TYPE_MASK_CLASS) {
                InputType.TYPE_CLASS_PHONE -> FieldKind.PHONE
                InputType.TYPE_CLASS_NUMBER, InputType.TYPE_CLASS_DATETIME -> FieldKind.NUMBER
                InputType.TYPE_CLASS_TEXT -> when (variation) {
                    InputType.TYPE_TEXT_VARIATION_PASSWORD,
                    InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD,
                    InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD -> FieldKind.PASSWORD
                    InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
                    InputType.TYPE_TEXT_VARIATION_WEB_EMAIL_ADDRESS -> FieldKind.EMAIL
                    InputType.TYPE_TEXT_VARIATION_URI -> FieldKind.WEB
                    else -> FieldKind.TEXT
                }
                else -> FieldKind.TEXT
            }
        }

        private fun enter(info: EditorInfo): Enter {
            if (info.imeOptions and EditorInfo.IME_FLAG_NO_ENTER_ACTION != 0) return Enter.NEW_LINE
            return when (info.imeOptions and EditorInfo.IME_MASK_ACTION) {
                EditorInfo.IME_ACTION_GO -> Enter.GO
                EditorInfo.IME_ACTION_SEARCH -> Enter.SEARCH
                EditorInfo.IME_ACTION_SEND -> Enter.SEND
                EditorInfo.IME_ACTION_NEXT -> Enter.NEXT
                EditorInfo.IME_ACTION_PREVIOUS -> Enter.PREVIOUS
                EditorInfo.IME_ACTION_DONE -> Enter.DONE
                else -> Enter.NEW_LINE
            }
        }

        private const val CAPITALS = InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS or
            InputType.TYPE_TEXT_FLAG_CAP_WORDS or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
    }
}
