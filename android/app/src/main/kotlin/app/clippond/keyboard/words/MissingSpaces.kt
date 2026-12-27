package app.clippond.keyboard.words

/** Finds two words where the space between them was left out, or where the touch meant for it hit a letter. */
internal class MissingSpaces(private val contexts: List<Context>, private val touches: Touches) {
    class Pair(val first: String, val second: String, val score: Float)

    private val keys = ByteArray(MOST_TOUCHES)
    private val found = ArrayList<Pair>()

    fun find(): List<Pair> {
        found.clear()
        val count = touches.count
        if (count !in 4..LONGEST) return found
        for (i in 0 until count) keys[i] = touches.letters[i].toByte()
        val asTyped = touches.asTyped()
        for (context in contexts) {
            for (cut in 1 until count) {
                val first = best(context, 0, cut) ?: continue
                add(context, first, best(context, cut, count - cut), asTyped + LEFT_OUT)
                if (cut + 1 < count && touches.space[cut] < LEFT_OUT) {
                    val cost = asTyped - touches.cost(cut, touches.letters[cut]) + touches.space[cut] + HIT_LETTER
                    add(context, first, best(context, cut + 1, count - cut - 1), cost)
                }
            }
        }
        return found
    }

    private fun add(context: Context, first: Int, second: Int?, cost: Float) {
        if (second == null) return
        val list = context.list
        val a = list.number(first)
        val b = list.number(second)
        // Both have to be common enough, as almost everything can be cut into rare words.
        if (list.cost(a) > RAREST || list.cost(b) > RAREST) return
        var follows = list.cost(b) + 1
        list.forFollowers(a) { word, after -> if (word == b) follows = after }
        found += Pair(list.text(first), list.text(second), cost + context.cost(a) + follows)
    }

    private fun best(context: Context, from: Int, length: Int): Int? {
        var word = context.list.wordsAt(keys, from, length)
        var best: Int? = null
        while (word != 0) {
            val number = context.list.number(word)
            val isFront = number in context.list.fronts
            if (!isFront && !context.list.isHidden(word) && (best == null || number < context.list.number(best))) best = word
            word = context.list.nextWord(word)
        }
        return best
    }

    private companion object {
        const val LEFT_OUT = 6f
        const val HIT_LETTER = 1f
        const val RAREST = 11f
    }
}
