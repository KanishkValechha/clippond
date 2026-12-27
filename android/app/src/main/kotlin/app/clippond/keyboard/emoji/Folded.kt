package app.clippond.keyboard.emoji

import java.text.Normalizer

private val MARKS = Regex("\\p{Mn}+")
private val NOT_IN_WORDS = Regex("[^\\p{L}\\p{N}+]+")

/** Small letters without accents, so that "cafe" finds "Café". */
internal fun fold(text: String): String {
    val small = text.lowercase()
    if (small.all { it < '\u0080' }) return small
    return Normalizer.normalize(small, Normalizer.Form.NFD).replace(MARKS, "")
        .replace("ß", "ss").replace("æ", "ae").replace("œ", "oe")
        .replace('ø', 'o').replace('ł', 'l').replace('đ', 'd').replace('ı', 'i')
}

internal fun wordsOf(folded: String): List<String> = folded.split(NOT_IN_WORDS).filter(String::isNotEmpty)

/** Whether `word` starts with `typed` but for one letter that is wrong, missing, too many or swapped with the next. */
internal fun startsNearly(word: String, typed: String): Boolean {
    val i = typed.commonPrefixWith(word).length
    if (i == typed.length) return true
    val rest = typed.substring(i + 1)
    return word.startsWith(rest, i + 1) ||
        word.startsWith(rest, i) ||
        word.startsWith(typed.substring(i), i + 1) ||
        i + 1 < typed.length && word.startsWith("${typed[i + 1]}${typed[i]}${typed.substring(i + 2)}", i)
}
