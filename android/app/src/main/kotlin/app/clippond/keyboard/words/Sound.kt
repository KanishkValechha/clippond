package app.clippond.keyboard.words

/**
 * What is left of a word that people spell by ear once its different spellings are the same: theek and thik, zyada and
 * jyada. Hindi in Latin letters has no right spelling, so none of them is a mistake for another.
 */
internal fun soundOf(word: String): String {
    var sound = word.lowercase()
    for ((written, spoken) in SAME) sound = sound.replace(written, spoken)
    return sound
}

/**
 * Whether `typed` is `word` without some of the vowels inside, as in chats: "bs" for "bas", "tmhara" for "tumhara". One
 * that is missing at the end is more often a slip.
 */
internal fun leavesOutVowels(typed: String, word: String): Boolean {
    if (typed.length !in 1..<word.length || typed.first() != word.first() || typed.last() != word.last()) return false
    var at = 0
    for (letter in word) if (at < typed.length && typed[at] == letter) at++ else if (letter !in "aeiou") return false
    return at == typed.length
}

/** In this order, as each goes on from what the ones before have left. */
private val SAME = listOf(
    // Long vowels and short ones.
    "aa" to "a", "ee" to "i", "ii" to "i", "oo" to "u", "uu" to "u",
    "ey" to "e", "ay" to "e", "ai" to "e", "ou" to "au",
    "w" to "v", "ph" to "f", "z" to "j", "x" to "ks", "q" to "k", "sh" to "s", "chh" to "ch", "ck" to "k",
).map { (written, spoken) -> Regex(written) to spoken } + listOf(
    Regex("([b-df-hj-np-tv-z])\\1") to "$1",
    // The breath in bh, dh or kh, and the end of nahin or yeh, which many leave out.
    Regex("(?<=[bcdgjkpt])h") to "",
    Regex("(?<=[aeiou])[hn]$") to "",
    Regex("y") to "i", Regex("ii") to "i", Regex("ie") to "e",
)
