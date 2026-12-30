package app.clippond.keyboard.words

import kotlin.math.ln
import kotlin.math.min

/** Finds the words that fit the touches best, walking the tree of every list and leaving out what can't win. */
internal class Search(private val contexts: List<Context>, private val learned: LearnedWords) {
    val touches = Touches()
    private val alignment = Alignment(touches)

    /** Words that end with the last touch, and words that go on after it. */
    val whole = Best(12)
    val longer = Best(12)

    /** What `source` is in [Best] for a learned word. `word` is then its place in [learnedNow]. */
    val learnedSource = contexts.size
    var learnedNow = emptyArray<LearnedWords.Entry>()
        private set
    private var learnedAfter = emptyMap<String, Int>()
    private var learnedAfterTotal = 0
    private var learnedTotal = 0

    /** For what comes after l' or dell' in the same word. */
    private val joined = contexts.map { lazy { Context(it.list) } }
    private var front = Best.NO_FRONT
    private lateinit var context: Context
    private val nodes = Array(LONGEST + 1) { WordList.Node() }
    private val path = ByteArray(LONGEST)
    private var source = 0
    private var most = 0f

    fun load(before: List<String>, personal: Boolean) {
        contexts.forEach { it.load(before) }
        learnedNow = if (personal) learned.entries else emptyArray()
        learnedTotal = learned.size
        learnedAfter = before.lastOrNull()?.let(learned::after).orEmpty()
        learnedAfterTotal = learnedAfter.values.sum()
    }

    /** Keeps nothing that may be erased before the next one. */
    fun forgetLearned() {
        learnedNow = emptyArray()
        learnedAfter = emptyMap()
    }

    fun run() {
        whole.clear(MOST)
        longer.clear(MOST)
        alignment.start()
        tryLearned()
        for (i in contexts.indices) searchList(i, contexts[i])
        for (i in contexts.indices) searchJoined(i)
    }

    private fun searchList(index: Int, context: Context) {
        source = index
        this.context = context
        tryLikely()
        // Most touches are nearly right, and what that finds makes the search for the others short.
        for (limit in LIMITS) {
            most = limit
            walk(context.list.trie, 1, false, 0f, MOST, true)
        }
    }

    /** Tries l'homme for "lhomme": what the first touches spell is one word, and the rest another. */
    private fun searchJoined(index: Int) {
        val list = contexts[index].list
        for (number in list.fronts) {
            val length = list.keysTo(list.place(number), path, 0)
            if (length >= touches.count || (0 until length).any { touches.letters[it] != path[it].toInt() }) continue
            front = number
            val rest = joined[index].value
            rest.load(number)
            rest.languageCost = contexts[index].cost(number)
            alignment.start(length)
            searchList(index, rest)
        }
        front = Best.NO_FRONT
    }

    private fun walk(first: Int, length: Int, alone: Boolean, parentCost: Float, parentDone: Float, fits: Boolean) {
        val list = context.list
        val node = nodes[length]
        var at = first
        while (at != 0) {
            list.read(at, alone, parentCost, node)
            val next = node.next
            val children = node.children
            val cost = node.cost
            val common = context.least(cost)
            path[length - 1] = node.letter.toByte()
            if (front != Best.NO_FRONT && length == 1 && node.letter !in SILENT_START) {
                at = next
                continue
            }
            val touching = if (fits) alignment.press(length, node.letter) else MOST
            val now = if (fits) alignment.whole(length) else MOST
            val done = min(parentDone + PER_LETTER, now)
            val mayFit = touching < most && touching + common < whole.limit
            val mayGoOn = min(done, touching) < most && min(done, touching) + LONGER + common < longer.limit
            if (mayFit || mayGoOn) {
                if (node.words != 0) offer(node.words, length, now, parentDone + PER_LETTER)
                if (children != 0 && length < LONGEST) {
                    walk(children, length + 1, list.isAlone(children), cost, done, mayFit || touching < most && mayGoOn)
                }
            }
            at = next
        }
    }

    private fun offer(first: Int, length: Int, now: Float, done: Float) {
        var word = first
        while (word != 0) {
            if (!context.list.isHidden(word)) {
                val cost = context.cost(context.list.number(word))
                whole.offer(now + cost, now, source, word, path, 0, length, front)
                if (done < MOST) longer.offer(done + LONGER + cost, done, source, word, path, 0, length, front)
            }
            word = context.list.nextWord(word)
        }
    }

    private fun tryLikely() {
        for (i in 0 until context.likelyCount) {
            val word = context.likely[i]
            if (context.list.isHidden(word)) continue
            tryWord(source, word, context.cost(context.list.number(word)), context.likelyKeys, i * LONGEST, context.likelyLengths[i])
        }
    }

    private fun tryLearned() {
        for (i in learnedNow.indices) {
            val entry = learnedNow[i]
            if (entry.isKnown) tryWord(learnedSource, i, learnedCost(entry), entry.keys, 0, entry.keys.size)
        }
    }

    fun learnedCost(entry: LearnedWords.Entry): Float {
        val alone = entry.count / (learnedTotal + 1000f)
        val after = learnedAfter[entry.word] ?: return -ln(alone * 0.5f)
        return -ln(alone * 0.5f + 0.7f * after / (learnedAfterTotal + 2f))
    }

    private fun tryWord(source: Int, word: Int, cost: Float, keys: ByteArray, from: Int, length: Int) {
        var done = MOST
        for (i in 1..length) {
            val least = alignment.press(i, keys[from + i - 1].toInt())
            if (i < length) done = min(done + PER_LETTER, alignment.whole(i))
            if (min(least + cost, whole.limit) >= whole.limit && min(least, done) + LONGER + cost >= longer.limit) return
        }
        val now = alignment.whole(length)
        whole.offer(now + cost, now, source, word, keys, from, length, front)
        done += PER_LETTER
        if (done < MOST) longer.offer(done + LONGER + cost, done, source, word, keys, from, length, front)
    }

    companion object {
        const val MOST = 40f

        /** a, e, h, i, o, u and y: what l' can stand before. */
        private val SILENT_START = intArrayOf(0, 4, 7, 8, 14, 20, 24)
        private val LIMITS = floatArrayOf(4f, 13f)

        /** What it costs that a word goes on after the last touch, and for each letter of that. */
        const val LONGER = 1.5f
        const val PER_LETTER = 0.15f
    }
}
