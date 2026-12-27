package app.clippond.keyboard.words

/** Finds the words whose keys lie along a finger's path. */
internal class SwipeSearch(private val contexts: List<Context>) {
    private val path = SwipePath()
    val best = Best(12)
    private val alignment = SwipeAlignment(path)
    private val nodes = Array(LONGEST + 1) { WordList.Node() }
    private val keys = ByteArray(LONGEST)
    private var source = 0
    private var most = 0f

    /** What `source` is in [best] for a learned word, whose place in `learned` is then `word`. */
    val learnedSource = contexts.size

    private var map = LetterKeys(LetterMap(IntArray(0), FloatArray(0), FloatArray(0)))

    /** The keys that the finger may have passed for `keys`: ü itself or the u that it is on. */
    private val passed = IntArray(LONGEST)

    /** False if this is no path at all. */
    fun load(points: FloatArray, map: LetterKeys): Boolean {
        this.map = map
        return path.load(points, map)
    }

    fun run(learned: Array<LearnedWords.Entry>, learnedCost: (LearnedWords.Entry) -> Float) {
        best.clear(MOST)
        for (i in learned.indices) {
            val entry = learned[i]
            if (entry.isKnown) tryWord(learnedSource, i, learnedCost(entry), entry.keys, 0, entry.keys.size, entry.word)
        }
        for ((index, context) in contexts.withIndex()) {
            for (i in 0 until context.likelyCount) {
                val word = context.likely[i]
                if (context.list.isHidden(word)) continue
                val from = i * LONGEST
                val length = context.likelyLengths[i]
                val text = if (map.accented.isEmpty()) "" else context.list.spell(context.likelyKeys, from, length, word)
                tryWord(index, word, context.cost(context.list.number(word)), context.likelyKeys, from, length, text)
            }
        }
        // Most fingers pass close to the right keys, and what that finds makes the search for the others short.
        for (limit in LIMITS) {
            most = limit
            for (i in contexts.indices) {
                source = i
                walk(contexts[i].list.trie, 1, false, 0f)
            }
        }
    }

    private fun walk(first: Int, length: Int, alone: Boolean, parentCost: Float) {
        val context = contexts[source]
        val node = nodes[length]
        var at = first
        while (at != 0) {
            context.list.read(at, alone, parentCost, node)
            val next = node.next
            val children = node.children
            val words = node.words
            val cost = node.cost
            val letter = node.letter
            keys[length - 1] = letter.toByte()
            tryKey(letter, length, words, children, cost)
            for (i in map.accentedOn.indices) if (map.accentedOn[i] == letter) tryKey(LETTERS + i, length, words, children, cost)
            at = next
        }
    }

    private fun tryKey(key: Int, length: Int, words: Int, children: Int, cost: Float) {
        val context = contexts[source]
        val least = alignment.press(length, key)
        if (least >= most || least + context.least(cost) * WORD_WEIGHT >= best.limit) return
        passed[length - 1] = key
        if (words != 0) offer(context, words, length)
        if (children != 0 && length < LONGEST) walk(children, length + 1, context.list.isAlone(children), cost)
    }

    private fun offer(context: Context, first: Int, length: Int) {
        val touching = alignment.whole(length)
        var word = first
        while (word != 0) {
            if (!context.list.isHidden(word)) {
                val cost = context.cost(context.list.number(word)) * WORD_WEIGHT + wrongKeys(context, word, length)
                best.offer(touching + cost, touching, source, word, keys, 0, length)
            }
            word = context.list.nextWord(word)
        }
    }

    /** What it costs that the finger passed ü for a word with u, or the other way round. */
    private fun wrongKeys(context: Context, word: Int, length: Int): Float {
        if (map.accented.isEmpty()) return 0f
        val text = context.list.spell(keys, 0, length, word)
        var cost = 0f
        var i = 0
        for (letter in text) {
            if (letter == '\'') continue
            val own = map.accented.indexOf(letter.lowercaseChar())
            if (own >= 0 && passed[i] < LETTERS) cost += PLAIN_KEY
            if (own < 0 && passed[i] >= LETTERS) cost += ACCENTED_KEY
            i += keysOf(letter)!!.length
        }
        return cost
    }

    private fun tryWord(source: Int, word: Int, cost: Float, keys: ByteArray, from: Int, length: Int, text: String) {
        for (i in 1..length) {
            if (alignment.press(i, keys[from + i - 1].toInt()) + cost * WORD_WEIGHT >= best.limit) return
        }
        // The search in the tree finds words with keys like ü anyway.
        if (text.any { map.accented.indexOf(it.lowercaseChar()) >= 0 }) return
        val touching = alignment.whole(length)
        best.offer(touching + cost * WORD_WEIGHT, touching, source, word, keys, from, length)
    }

    private companion object {
        const val MOST = 60f
        val LIMITS = floatArrayOf(5f, 25f)
        const val WORD_WEIGHT = 0.7f
        const val PLAIN_KEY = 1.5f
        const val ACCENTED_KEY = 6f
    }
}
