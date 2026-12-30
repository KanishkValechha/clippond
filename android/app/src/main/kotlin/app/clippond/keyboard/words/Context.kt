package app.clippond.keyboard.words

import kotlin.math.exp
import kotlin.math.ln
import kotlin.math.max

/** What the words before say about the next one, in one language. */
internal class Context(val list: WordList) {
    private val known = ByteArray(list.size)
    private var previous = NONE

    /** Added to the cost of every word that is not known to follow. */
    private var others = 0f

    /** How unlikely this language is, set by [Languages]. */
    var languageCost = 0f

    /** The words that the previous one makes much more likely, with their keys side by side. */
    val likely = IntArray(MOST_LIKELY)
    val likelyKeys = ByteArray(MOST_LIKELY * LONGEST)
    val likelyLengths = IntArray(MOST_LIKELY)
    var likelyCount = 0
        private set

    /** The least that a word can cost here whose cost in the list is `cost`, unless it is a likely one. */
    fun least(cost: Float): Float = cost + others + languageCost

    fun cost(word: Int): Float {
        val steps = known[word].toInt() and 0xFF
        return languageCost + if (steps == 0) list.cost(word) + others else (steps - 1) * COST_STEP
    }

    fun load(before: List<String>) = load(if (before.isEmpty()) START else number(before.last()))

    fun load(word: Int) {
        if (word == previous) return
        if (previous != NONE) list.forFollowers(previous) { follower, _ -> known[follower] = 0 }
        previous = if (word == UNKNOWN) NONE else word
        likelyCount = 0
        others = 0f
        if (word == UNKNOWN) return
        var followed = 0f
        var alone = 0f
        list.forFollowers(word) { follower, cost ->
            known[follower] = (cost / COST_STEP + 1.5f).toInt().toByte()
            followed += exp(-cost)
            alone += exp(-list.cost(follower))
        }
        others = -ln(max(0.03f, 1 - followed) / max(0.03f, 1 - alone))
        collectLikely(word)
    }

    fun forLikely(use: (Int) -> Unit) {
        if (previous != NONE) list.forFollowers(previous) { follower, _ -> use(follower) }
    }

    private fun collectLikely(word: Int) {
        // Each step lets less likely ones in, until there are too many.
        val gains = IntArray(200)
        list.forFollowers(word) { follower, cost -> gains[gain(follower, cost)]++ }
        var least = gains.size
        var room = MOST_LIKELY
        while (least > 1 && gains[least - 1] <= room) room -= gains[--least]
        list.forFollowers(word) { follower, cost ->
            if (gain(follower, cost) >= least) {
                likely[likelyCount] = list.place(follower)
                likelyLengths[likelyCount] = list.keysTo(likely[likelyCount], likelyKeys, likelyCount * LONGEST)
                likelyCount++
            }
        }
    }

    private fun gain(follower: Int, cost: Float): Int =
        ((list.cost(follower) + others - cost) * 10).toInt().coerceIn(0, 199)

    /** The word as the list has it: "The" at the start of a sentence is "the", and l'homme goes on like homme. */
    private fun number(word: String): Int {
        val plain = word.replace('’', '\'')
        val found = findAnyCase(plain)
        if (found >= 0 || '\'' !in plain) return found
        return findAnyCase(plain.substringAfterLast('\''))
    }

    fun findAnyCase(word: String): Int {
        val exact = list.find(word)
        if (exact >= 0) return exact
        val small = list.find(word.lowercase())
        return if (small >= 0) small else list.find(word.lowercase().replaceFirstChar { it.uppercaseChar() }).takeIf { it >= 0 } ?: UNKNOWN
    }

    private companion object {
        const val START = -1
        const val UNKNOWN = -2
        const val NONE = -3
        const val MOST_LIKELY = 600
    }
}

/** Which of the active languages somebody is writing in, judged by the last words. Without any it is the first one. */
internal class Languages(private val contexts: List<Context>) {
    /** Hinglish goes from one language to the other every few words, so neither is ever far away. */
    private val leastLikely = if (contexts.any { it.list.isSpelledByEar }) LEAST_LIKELY_IN_HINGLISH else LEAST_LIKELY

    /** -ln of how likely each language is. */
    private val now = FloatArray(contexts.size) { if (it == 0) 0f else OTHER }
    private val atStart = FloatArray(contexts.size)
    private var first: String? = null

    fun load(before: List<String>) {
        if (contexts.size < 2) return
        if (before.isEmpty() || before[0] != first) {
            // A new sentence is probably in the same language as the last one, or else in the first.
            for (i in now.indices) atStart[i] = (now[i] + if (i == 0) 0f else OTHER) / 2
            settle(atStart)
            first = before.firstOrNull()
        }
        atStart.copyInto(now)
        for (word in before.takeLast(6)) {
            for (i in now.indices) {
                val list = contexts[i].list
                val number = contexts[i].findAnyCase(word)
                now[i] = now[i] * 0.85f + if (number >= 0) list.cost(number) else UNKNOWN_WORD
            }
            settle(now)
        }
        for (i in now.indices) contexts[i].languageCost = now[i] * WEIGHT
    }

    private fun settle(costs: FloatArray) {
        val least = costs.min()
        for (i in costs.indices) costs[i] = (costs[i] - least).coerceAtMost(leastLikely)
    }

    private companion object {
        const val UNKNOWN_WORD = 14f

        /** Only a word or two in another language outweigh this. */
        const val OTHER = 5f
        const val LEAST_LIKELY = 7f
        const val LEAST_LIKELY_IN_HINGLISH = 3f
        const val WEIGHT = 0.8f
    }
}
