package app.clippond.keyboard.words

import kotlin.math.min

/**
 * Judges how likely it is that somebody meant a word that no list has, such as a name. The cost is of the same kind as
 * that of a known word, so that the two can be compared.
 */
internal class UnknownWords(private val contexts: List<Context>) {
    fun cost(typed: String, insideSentence: Boolean): Float {
        var least = Float.MAX_VALUE
        for (context in contexts) least = min(least, cost(typed, context))
        // Who presses Shift within a sentence is writing a name.
        return if (insideSentence && Case.of(typed) == Case.FIRST) least - NAME else least
    }

    private fun cost(typed: String, context: Context): Float {
        val list = context.list
        val small = typed.lowercase()
        var least = NOT_SEEN + letters(small, list)
        if (list.hasSeen(small)) least = min(least, SEEN)
        least = min(least, inflected(small, list))
        if (small.endsWith("'s")) knownCost(typed.dropLast(2), context)?.let { least = min(least, it + SUFFIX) }
        for (front in list.fronts) {
            val text = list.text(list.place(front))
            if (small.length > text.length + 2 && small.startsWith(text)) {
                knownCost(typed.drop(text.length), context)?.let { least = min(least, it + SUFFIX) }
            }
        }
        if (list.makesCompounds) least = min(least, compound(small, context))
        return least + context.languageCost
    }

    private fun knownCost(word: String, context: Context): Float? {
        val number = context.findAnyCase(word)
        if (number >= 0) return context.list.cost(number)
        return if (context.list.hasSeen(word.lowercase())) SEEN else null
    }

    /** How unusual the letters are, from the one at `from` to the end. */
    private fun letters(small: String, list: WordList, from: Int = 0): Float {
        var first = 0
        var second = 0
        var sum = 0f
        keysOf(small).orEmpty().plus('`').forEachIndexed { i, key ->
            val letter = key - '`'
            if (i >= from) sum += list.letterCost(first, second, letter)
            first = second
            second = letter
        }
        return sum
    }

    /** A list never has every form of a word, so a known start with a usual ending is probably no mistake. */
    private fun inflected(small: String, list: WordList): Float {
        val text = keysOf(small) ?: return Float.MAX_VALUE
        val keys = ByteArray(text.length) { (text[it] - 'a').toByte() }
        var least = Float.MAX_VALUE
        for (cut in maxOf(4, keys.size - 3) until keys.size) {
            val start = list.follow(keys, 0, cut) ?: break
            least = min(least, start.cost + INFLECTED + letters(small, list, cut))
        }
        return least
    }

    /** Haustür is Haus and Tür, and Geburtstagskuchen has an s in between. */
    private fun compound(small: String, context: Context): Float {
        var least = Float.MAX_VALUE
        for (cut in 3..small.length - 4) {
            val start = small.substring(0, cut)
            val first = knownCost(start, context) ?: start.takeIf { it.length > 4 && it.endsWith("s") }
                ?.let { knownCost(it.dropLast(1), context) } ?: continue
            val second = knownCost(small.substring(cut), context) ?: continue
            least = min(least, first + second + JOINT)
        }
        return least
    }

    private companion object {
        const val NOT_SEEN = 4f
        const val SEEN = 13.5f
        const val NAME = 4f
        const val SUFFIX = 3f
        const val JOINT = 0f
        const val INFLECTED = 5f
    }
}
