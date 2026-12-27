package app.clippond.keyboard.words

/** The words most likely to come next, before the first touch. */
internal class Following(private val contexts: List<Context>) {
    fun words(search: Search): List<String> {
        val found = ArrayList<Pair<String, Float>>()
        for (context in contexts) {
            val list = context.list
            val numbers = IntArray(EACH)
            val costs = FloatArray(EACH) { Float.MAX_VALUE }
            fun offer(number: Int, cost: Float) {
                if (cost >= costs[EACH - 1] || number in numbers && costs[numbers.indexOf(number)] <= cost) return
                var at = EACH - 1
                while (at > 0 && costs[at - 1] > cost) {
                    costs[at] = costs[at - 1]
                    numbers[at] = numbers[at - 1]
                    at--
                }
                costs[at] = cost
                numbers[at] = number
            }
            context.forLikely { offer(it, context.cost(it)) }
            for (number in 0 until minOf(COMMON, list.size)) offer(number, context.cost(number))
            for (i in numbers.indices) {
                if (costs[i] == Float.MAX_VALUE) continue
                val place = list.place(numbers[i])
                if (!list.isHidden(place)) found += list.text(place) to costs[i]
            }
        }
        for (entry in search.learnedNow) if (entry.isKnown) found += entry.word to search.learnedCost(entry)
        return found.sortedBy { it.second }.map { it.first }.distinct()
    }

    private companion object {
        const val EACH = 12
        const val COMMON = 40
    }
}
