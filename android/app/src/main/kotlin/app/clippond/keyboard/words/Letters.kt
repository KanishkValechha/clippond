package app.clippond.keyboard.words

import java.text.Normalizer

internal const val LETTERS = 26
internal const val LONGEST = 24

/**
 * The keys that spell a letter or word: a to z without case, accents or apostrophes, so `L'été` is `lete`.
 * Null if other characters are in it.
 */
internal fun keysOf(word: String): String? {
    if (word.all { it in 'a'..'z' }) return word
    val keys = StringBuilder(word.length)
    for (letter in word) if (letter != '\'' && letter != '’') keys.append(keysOf(letter) ?: return null)
    return keys.toString()
}

internal fun keysOf(letter: Char): String? = when (letter) {
    in 'a'..'z' -> letter.toString()
    in 'A'..'Z' -> letter.lowercase()
    'ß', 'ẞ' -> "ss"
    'œ', 'Œ' -> "oe"
    'æ', 'Æ' -> "ae"
    else -> Normalizer.normalize(letter.toString(), Normalizer.Form.NFD)[0].lowercaseChar()
        .takeIf { it in 'a'..'z' }?.toString()
}

/** How somebody used Shift in a word. */
internal enum class Case {
    SMALL, FIRST, ALL, MIXED;

    /** Puts a word from the list in the same case. Words that always have capitals keep them. */
    fun apply(word: String): String = when (this) {
        FIRST -> word.replaceFirstChar { it.uppercaseChar() }
        ALL -> word.uppercase()
        SMALL, MIXED -> word
    }

    companion object {
        fun of(word: String): Case {
            val letters = word.filter { it.isLetter() }
            val capitals = letters.count { it.isUpperCase() }
            return when {
                capitals == 0 -> SMALL
                capitals == 1 && letters[0].isUpperCase() -> FIRST
                capitals == letters.length -> ALL
                else -> MIXED
            }
        }
    }
}
