package app.clippond.keyboard.keys

import app.clippond.R
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.typing.Field
import app.clippond.keyboard.typing.FieldKind

/** Keys side by side. Rows with fewer keys than the widest one stand in the middle. */
data class Row(val keys: List<Key>, val height: Float = 1f, val letters: Boolean = false)

/** Says which keys are on a page, but not where. [Board] does that. */
class Boards(
    private val settings: KeyboardSettings,
    private val language: Language,
    private val field: Field,
    /** The sign of the money that is used where the phone is. */
    private val currency: String,
) {
    fun rows(page: Page): List<Row> = when (page) {
        Page.LETTERS -> letters()
        Page.SYMBOLS -> symbols(SYMBOLS, "=\\<", Page.MORE_SYMBOLS)
        Page.MORE_SYMBOLS -> symbols(MORE_SYMBOLS, "½→", Page.MATH)
        Page.MATH -> symbols(MATH, "?123", Page.SYMBOLS)
        Page.NUMBERS -> if (field.isPin) pin() else numbers()
        Page.PHONE -> phone()
        Page.EDIT -> edit()
    }

    private val hasNumberRow get() = settings.numberRow || field.isPassword

    private fun letters(): List<Row> {
        val letters = (settings.arrangements[language] ?: language.usual).letters
        val rows = letters.mapIndexed { r, row -> row.mapIndexed { i, letter -> letter(letter, hint(r, i)) } }
        // The keys at both ends share what the letters leave, but stay large enough to hit.
        val spare = ((letters.maxOf { it.size } - rows[2].size) / 2f).coerceAtLeast(1f)
        val last = listOf(SHIFT.copy(width = spare)) + rows[2] + DELETE.copy(width = spare)
        return buildList {
            if (hasNumberRow) add(Row(DIGITS.map(::digit), height = 0.8f))
            add(Row(rows[0], letters = true))
            add(Row(rows[1], letters = true))
            add(Row(last, letters = true))
            add(lettersBottom())
        }
    }

    private fun letter(letter: String, hint: String?): Key {
        val accents = language.accents[letter].orEmpty()
        // An English writer rarely needs an accent, and others all the time.
        val more = if (language == Language.ENGLISH) listOfNotNull(hint) + accents else accents + listOfNotNull(hint)
        return Key(Does.Type(letter), more = more, hint = hint, shifted = if (letter == "i") capitalI else null)
    }

    /** Turkish has a capital i with a dot. */
    private val capitalI get() = if (language == Language.TURKISH) "İ" else null

    private fun hint(row: Int, column: Int): String? = when {
        !settings.hints -> null
        row == 0 -> if (hasNumberRow) FIRST_HINTS.getOrNull(column) else DIGITS.getOrNull(column)
        row == 1 -> SECOND_HINTS.getOrNull(column)?.let { if (it == "$") currency else it }
        else -> THIRD_HINTS.getOrNull(column)
    }

    private fun digit(d: String) = Key(Does.Type(d), more = ON_DIGITS[d].orEmpty(), look = Look.LETTER)

    private fun lettersBottom(): Row {
        val comma = when {
            field.kind == FieldKind.EMAIL -> sign("@", ",", "_", "-", "+")
            field.kind == FieldKind.WEB -> sign("/", ":", "-", "_", ",", "?", "=", "&")
            settings.emojiKey -> EMOJI.copy(more = listOf(",", ";", "'", "\""))
            else -> sign(",", "'", "\"", ";", ":", "-")
        }
        val stop = when (field.kind) {
            FieldKind.EMAIL, FieldKind.WEB -> sign(".", ".com", ".org", ".net", ".in", ".de", ".eu")
            else -> sign(".", "?", "!", "'", "\"", ":", ";", "-", "/", "(", ")", "…")
        }
        return Row(
            listOfNotNull(
                Key(Does.Show(Page.SYMBOLS), "?123", width = 1.5f, look = Look.OTHER),
                comma,
                Key(Does.NextLanguage, icon = R.drawable.ic_key_language, look = Look.OTHER)
                    .takeIf { settings.languages.size > 1 },
                SPACE,
                stop,
                enter(),
            ),
        )
    }

    private fun symbols(rows: List<List<String>>, nextLabel: String, next: Page): List<Row> {
        val keys = rows.map { row -> row.map { symbol(if (it == "$") currency else it) } }
        val turn = Key(Does.Show(next), nextLabel, width = 1.5f, look = Look.OTHER)
        return listOf(
            Row(keys[0]),
            Row(keys[1]),
            Row(listOf(turn) + keys[2] + DELETE.copy(width = 1.5f)),
            Row(
                listOf(
                    TO_LETTERS,
                    sign(","),
                    Key(Does.Show(Page.NUMBERS), "12\n34", look = Look.OTHER),
                    SPACE,
                    sign(".", "…"),
                    enter(),
                ),
            ),
        )
    }

    private fun symbol(s: String) = Key(Does.Type(s), more = if (s == currency) MONEY - s else ON_SYMBOLS[s] ?: ON_DIGITS[s].orEmpty())

    private fun numbers(): List<Row> {
        val point = if (field.kind == FieldKind.NUMBER && field.decimal) "." else ","
        val other = if (point == ".") "," else "."
        return listOf(
            Row(listOf(side("+", "×", "*", "÷", "%")) + big("1", "2", "3") + DELETE),
            Row(listOf(side("-", "_", "~")) + big("4", "5", "6") + SPACE.copy(width = 1f, look = Look.OTHER)),
            Row(listOf(side("/", ":", "(", ")")) + big("7", "8", "9") + side("=", "%", currency, "#")),
            Row(listOf(TO_LETTERS.copy(width = 1f), side(other)) + big("0") + side(point) + enter().copy(width = 1f)),
        )
    }

    /** Nothing else can be typed there. */
    private fun pin() = listOf(
        Row(big("1", "2", "3")),
        Row(big("4", "5", "6")),
        Row(big("7", "8", "9")),
        Row(listOf(DELETE) + big("0") + enter().copy(width = 1f)),
    )

    private fun phone() = listOf(
        Row(big("1", "2", "3") + DELETE),
        Row(big("4", "5", "6") + side("-", "(", ")", "/", ".")),
        Row(big("7", "8", "9") + SPACE.copy(width = 1f, look = Look.OTHER)),
        Row(
            listOf(
                side("*", ",", ";", "P", "W"),
                Key(Does.Type("0"), hint = "+", more = listOf("+")),
                side("#"),
                enter().copy(width = 1f),
            ),
        ),
    )

    private fun big(vararg digits: String) = digits.map { Key(Does.Type(it)) }

    private fun side(text: String, vararg more: String) = Key(Does.Type(text), more = more.toList(), look = Look.OTHER)

    private fun edit() = listOf(
        Row(listOf(edit(EditKey.START), edit(EditKey.UP), edit(EditKey.END), edit(EditKey.CUT), DELETE)),
        Row(
            listOf(
                edit(EditKey.LEFT), edit(EditKey.SELECT), edit(EditKey.RIGHT), edit(EditKey.COPY),
                edit(EditKey.SELECT_ALL),
            ),
        ),
        Row(
            listOf(
                edit(EditKey.UNDO), edit(EditKey.DOWN), edit(EditKey.REDO), edit(EditKey.PASTE),
                enter().copy(width = 1f),
            ),
        ),
        if (field.isPin) Row(listOf(Key(Does.Show(Page.NUMBERS), "123", look = Look.OTHER)))
        else Row(listOf(TO_LETTERS.copy(width = 1f), SPACE.copy(width = 3f), sign("."))),
    )

    private fun edit(how: EditKey) = Key(Does.Edit(how), icon = EDIT_ICONS[how] ?: 0, look = Look.LETTER)

    private fun sign(text: String, vararg more: String) = Key(Does.Type(text), more = more.toList(), look = Look.OTHER)

    private fun enter() = Key(Does.Enter, width = 1.5f, look = Look.MAIN)

    private companion object {
        val SHIFT = Key(Does.Shift, icon = R.drawable.ic_key_shift, look = Look.OTHER)
        val DELETE = Key(Does.Delete, icon = R.drawable.ic_key_delete, look = Look.OTHER)
        val EMOJI = Key(Does.Emoji, icon = R.drawable.ic_key_emoji, look = Look.OTHER)
        /** Takes the width that the others leave. */
        val SPACE = Key(Does.Space, width = 0f, look = Look.SPACE)
        val TO_LETTERS = Key(Does.Show(Page.LETTERS), "ABC", width = 1.5f, look = Look.OTHER)

        val EDIT_ICONS = mapOf(
            EditKey.LEFT to R.drawable.ic_key_left,
            EditKey.RIGHT to R.drawable.ic_key_right,
            EditKey.UP to R.drawable.ic_key_up,
            EditKey.DOWN to R.drawable.ic_key_down,
        )

        fun signs(row: String) = row.split(' ')

        val DIGITS = signs("1 2 3 4 5 6 7 8 9 0")
        val FIRST_HINTS = signs("% ^ ~ | [ ] < > { }")
        val SECOND_HINTS = signs("@ # $ & _ - + ( ) = \\")
        val THIRD_HINTS = signs("* \" ' : ; ! ? / \\")

        val SYMBOLS = listOf(
            DIGITS,
            signs("@ # $ & _ - + ( ) /"),
            signs("* \" ' : ; ! ?"),
        )
        val MORE_SYMBOLS = listOf(
            signs("~ ` | ^ ° = { } [ ]"),
            signs("€ £ ¥ ₹ ¢ % < > \\ •"),
            signs("© ® ™ § ¶ ¿ ¡"),
        )
        val MATH = listOf(
            signs("← ↑ → ↓ ↔ ⇒ ½ ⅓ ¼ ¾"),
            signs("± × ÷ ≈ ≠ ≤ ≥ ∞ √ π"),
            signs("∑ ∆ Ω µ ✓ ★ ♪"),
        )
        val MONEY = signs("$ € £ ₹ ¥ ¢ ₩ ₽ ₺ ₴ ₦ ₿")
        val ON_DIGITS = mapOf(
            "1" to signs("¹ ½ ⅓ ¼ ⅛"),
            "2" to signs("² ⅔"),
            "3" to signs("³ ¾ ⅜"),
            "4" to signs("⁴"),
            "5" to signs("⁵ ⅝"),
            "6" to signs("⁶"),
            "7" to signs("⁷ ⅞"),
            "8" to signs("⁸"),
            "9" to signs("⁹"),
            "0" to signs("⁰ ∅ ⁿ"),
        )
        val ON_SYMBOLS = mapOf(
            "#" to signs("№"),
            "-" to signs("– — ·"),
            "+" to signs("±"),
            "(" to signs("[ { <"),
            ")" to signs("] } >"),
            "/" to signs("\\ | ÷"),
            "*" to signs("× • † ‡ ★"),
            "\"" to signs("„ “ ” « »"),
            "'" to signs("‚ ‘ ’ ‹ ›"),
            "!" to signs("¡"),
            "?" to signs("¿ ‽"),
            "=" to signs("≠ ≈ ≡"),
            "<" to signs("≤ « ‹"),
            ">" to signs("≥ » ›"),
            "%" to signs("‰ ℅"),
            "°" to signs("′ ″"),
            "•" to signs("◦ ▪ ◆ ·"),
            "→" to signs("⇒ ➜"),
            "π" to signs("Π"),
        )
    }
}
