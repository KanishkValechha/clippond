package app.clippond.keyboard.words

import java.io.File
import java.nio.ByteBuffer

/** Measures an engine on sentences that the word lists were not made from. */
class Quality(private val language: String, private val engine: WordEngine, private val map: LetterMap) {
    var words = 0
    var rightBefore = 0
    var rightAfter = 0
    var typedRight = 0
    var spoiled = 0
    var top3 = 0
    var nextTop3 = 0
    var keys = 0
    var keysNeeded = 0
    var swipes = 0
    var swipe1 = 0
    var swipe3 = 0

    /** Why a word stayed wrong: what was typed is a word too, or the right one came first but wasn't sure enough. */
    var missedKnown = 0
    var missedShy = 0
    val wrong = ArrayList<String>()
    val missed = ArrayList<String>()
    val wrongSwipes = ArrayList<String>()
    val suggestTimes = ArrayList<Long>()
    val swipeTimes = ArrayList<Long>()

    init {
        engine.letters = map
    }

    /** Sentences as lists of words. The first has a capital only if it always has. */
    fun typing(sentences: List<List<String>>, seed: Int = 1, everyKey: Boolean = true) {
        val typist = Typist(map, seed)
        for (sentence in sentences) for ((i, word) in sentence.withIndex()) {
            val before = sentence.subList(maxOf(0, i - 4), i)
            if (keysOf(word) == null) continue
            words++
            // Who wants "its" and "it's" kept apart has to say so, and knows it.
            val bare = map.bare(word)
            val exact = bare != word && engine.knows(bare)
            val touches = typist.type(word, exact)
            val typed = touches.text()
            val start = System.nanoTime()
            val result = engine.suggest(touches, before)
            suggestTimes += System.nanoTime() - start
            val written = result.correction ?: typed
            if (typed == word) rightBefore++
            if (written != word) {
                if (engine.knows(typed)) missedKnown++ else if (result.correction == null && result.words.firstOrNull() == word) missedShy++
            }
            if (written == word) rightAfter++ else missed += (if (engine.knows(typed)) "KNOWN " else "") + "$typed -> $written ($word) ${before.takeLast(2)} ${result.words.take(3)}"
            if (word in result.words.take(3)) top3++
            if (typed == word) {
                typedRight++
                if (result.correction != null) {
                    spoiled++
                    wrong += "$typed -> ${result.correction} ${before.takeLast(2)}"
                }
            }
            val expected = engine.next(before).take(3)
            if (word in expected) nextTop3++
            if (everyKey) {
                keys += word.length + 1
                keysNeeded += if (word in expected) 1 else (1..touches.size).firstOrNull {
                    word in engine.suggest(touches.subList(0, it), before).words.take(3)
                }?.let { minOf(it, word.length) + 1 } ?: (word.length + 1)
            }
        }
    }

    fun swiping(sentences: List<List<String>>, seed: Int = 2) {
        val typist = Typist(map, seed)
        for (sentence in sentences) for ((i, word) in sentence.withIndex()) {
            val keys = keysOf(word) ?: continue
            // A path needs two keys at least.
            if (keys.toSet().size < 2) continue
            val before = sentence.subList(maxOf(0, i - 4), i)
            val path = typist.swipe(word)
            val start = System.nanoTime()
            val found = engine.swipe(path, before)
            swipeTimes += System.nanoTime() - start
            swipes++
            if (word in found.take(3)) swipe3++
            if (found.firstOrNull() == word) swipe1++ else if (engine.knows(word)) wrongSwipes += "$word -> ${found.take(4)} ${before.takeLast(2)}"
        }
    }

    fun report(): String {
        fun share(n: Int, of: Int) = "%.1f%%".format(100.0 * n / maxOf(1, of))
        fun p(times: List<Long>, share: Double) = "%.2f".format((times.sorted().getOrNull((times.size * share).toInt()) ?: 0L) / 1e6)
        return "$language: $words words, right ${share(rightBefore, words)} -> ${share(rightAfter, words)}, " +
            "(missed: known ${share(missedKnown, words)}, shy ${share(missedShy, words)}) spoiled ${"%.2f%%".format(100.0 * spoiled / maxOf(1, typedRight))}, top 3 ${share(top3, words)}, " +
            "keys saved ${share(keys - keysNeeded, keys)}, next ${share(nextTop3, words)}, " +
            "swipe ${share(swipe1, swipes)} / ${share(swipe3, swipes)}, " +
            "ms p50 ${p(suggestTimes, 0.5)} p95 ${p(suggestTimes, 0.95)}, swipe p50 ${p(swipeTimes, 0.5)} p95 ${p(swipeTimes, 0.95)}"
    }

    companion object {
        private val WORD = Regex("""\p{L}+(?:['’]\p{L}+)*""")

        fun list(file: File) = WordList(ByteBuffer.allocateDirect(file.length().toInt()).apply { put(file.readBytes()).flip() })

        /** The words of a line, with the first one in small letters if a list knows it that way. */
        fun sentence(line: String, lists: List<WordList>): List<String> {
            val words = WORD.findAll(line.split(Regex("[.!?:;]")).first()).map { it.value.replace('’', '\'') }.toMutableList()
            if (words.isNotEmpty() && lists.any { it.contains(words[0].lowercase()) }) words[0] = words[0].lowercase()
            return words
        }
    }
}
