package app.clippond.keyboard.typing

import java.text.BreakIterator
import java.util.Locale

// What the text before the cursor says.

private val WORD = Regex("""[\p{L}\p{M}\p{N}]+(?:['’-][\p{L}\p{M}\p{N}]+)*""")
private val LAST_WORD = Regex("""[\p{L}\p{M}]+(?:['’][\p{L}\p{M}]+)*\z""")

/** The last words of the sentence that this ends in. */
internal fun lastWords(text: String): List<String> {
    val sentence = text.substring(text.indexOfLast { it in ".!?\n" } + 1)
    return WORD.findAll(sentence).map { it.value }.toList().takeLast(3)
}

/** The word that the cursor stands right behind, or "". */
internal fun wordAtEnd(text: String): String = LAST_WORD.find(text)?.value.orEmpty()

/** How many characters there are to the start of the word that is so many words back. */
internal fun lengthOfWords(text: String, count: Int): Int {
    var at = text.length
    repeat(count) {
        while (at > 0 && !text[at - 1].isLetterOrDigit()) at--
        while (at > 0 && (text[at - 1].isLetterOrDigit() || text[at - 1] in "'’")) at--
    }
    return text.length - at
}

/** Where the last character starts, as a reader sees it. An emoji can be many. */
internal fun startOfLastCharacter(text: String, locale: Locale): Int {
    if (text.isEmpty()) return 0
    val characters = BreakIterator.getCharacterInstance(locale)
    characters.setText(text)
    return characters.preceding(text.length).coerceAtLeast(0)
}

internal fun endsWithWordAndSpace(text: String): Boolean =
    text.length > 1 && text.last() == ' ' && text[text.length - 2].let { it.isLetterOrDigit() || it in ")\"'”’»" }

/** The next word doesn't belong to what is there. */
internal fun needsSpaceBeforeWord(text: String): Boolean {
    val last = text.lastOrNull() ?: return false
    return last.isLetterOrDigit() || last in ".,!?;:)]}\"”»%"
}
