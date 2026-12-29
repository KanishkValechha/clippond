package app.clippond.keyboard.emoji

/**
 * The names and keywords of all emoji in one language. The words are sorted, so that
 * those with the same beginning are neighbours.
 */
internal class EmojiNames private constructor(
    private val tones: List<String>,
    private val names: List<String>,
    private val words: Array<String>,
    /** For each word the emoji it leads to, together with how well it says what they are. */
    private val leads: Array<IntArray>,
) {
    /** How many emoji have a name, with those that this phone can't draw. */
    val size get() = names.size

    fun name(index: Int) = names[index]

    fun toneName(tone: Int) = tones[tone - 1]

    /** Raises `scores` of the emoji with a word that starts with `typed`. False if there is none. */
    fun find(typed: String, scores: IntArray): Boolean {
        val first = words.binarySearch(typed).let { if (it < 0) -it - 1 else it }
        var i = first
        while (i < words.size && words[i].startsWith(typed)) {
            raise(scores, i, if (words[i].length == typed.length) WHOLE_WORD else 0)
            i++
        }
        return i > first
    }

    /** The same for a word with a typing mistake in it. */
    fun findNearly(typed: String, scores: IntArray) {
        words.forEachIndexed { i, word -> if (startsNearly(word, typed)) raise(scores, i, 0) }
    }

    private fun raise(scores: IntArray, word: Int, more: Int) {
        for (lead in leads[word]) {
            val emoji = lead / WORTH
            scores[emoji] = maxOf(scores[emoji], lead % WORTH + more)
        }
    }

    companion object {
        private const val WORTH = 32
        private const val WHOLE_WORD = 12
        private const val KEYWORD = 1
        private const val IN_NAME = 10

        /** The most that one word can give. */
        const val BEST = WORTH

        fun parse(lines: List<String>): EmojiNames {
            val names = ArrayList<String>(lines.size)
            val found = HashMap<String, HashMap<Int, Int>>(8192)
            lines.drop(Emoji.TONES.size).forEachIndexed { emoji, line ->
                val parts = line.split('|')
                names += parts[0]
                val inName = wordsOf(fold(parts[0]))
                // "Dog" says more about "dog" than about "hot dog".
                val worth = IN_NAME - minOf(inName.size, 6)
                for (word in inName) found.getOrPut(word, ::HashMap)[emoji] = worth
                for (keyword in parts.drop(1)) {
                    for (word in wordsOf(fold(keyword))) found.getOrPut(word, ::HashMap).putIfAbsent(emoji, KEYWORD)
                }
            }
            val words = found.keys.toTypedArray().apply { sort() }
            val leads = Array(words.size) { i ->
                found.getValue(words[i]).map { (emoji, worth) -> emoji * WORTH + worth }.toIntArray()
            }
            return EmojiNames(lines.take(Emoji.TONES.size), names, words, leads)
        }
    }
}
