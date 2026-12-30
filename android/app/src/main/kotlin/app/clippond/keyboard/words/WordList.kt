package app.clippond.keyboard.words

import java.nio.ByteBuffer
import java.nio.ByteOrder

/** Costs in a word list are -ln(probability) in steps of this size. */
internal const val COST_STEP = 1f / 16
private const val FOLLOWER_STEP = 0.6f
private const val SPELLED = 0xC0
private const val APOSTROPHE = 7

/**
 * The words of one language, read in place from the file that `android/words/pack.py` writes and describes.
 * Words have numbers, the most common first. `file` can be a mapped asset, and nothing here changes it.
 */
class WordList(file: ByteBuffer) {
    private val bytes = file.duplicate().order(ByteOrder.BIG_ENDIAN)
    private val base = bytes.position()
    internal val trie: Int
    internal val size: Int
    private val followersStart: Int

    /** Words that others are joined to, such as l' in l'homme. */
    internal val fronts: IntArray

    /** Whether people make words of others all the time, as in German. */
    internal val makesCompounds: Boolean

    /** Whether a word may be spelled in several ways, as in Hinglish, and stands beside English ones all the time. */
    internal val isSpelledByEar: Boolean
    private val seen: Int
    private val seenBits: Long
    private val accents = Array(LETTERS) { CharArray(0) }
    private val letterCosts: Int
    private val costs: ByteArray

    init {
        require(bytes.remaining() > 28 && bytes.getInt(base) == 0x43574C32) { "not a word list" }
        trie = base + bytes.getInt(base + 4)
        size = bytes.getInt(base + 8)
        followersStart = base + bytes.getInt(base + 12)
        val frontsStart = base + bytes.getInt(base + 16)
        makesCompounds = byte(frontsStart) == 1
        isSpelledByEar = byte(frontsStart) == 2
        fronts = IntArray(byte(frontsStart + 1)) { bytes.getChar(frontsStart + 2 + 2 * it).code }
        seen = base + bytes.getInt(base + 20)
        seenBits = (base + bytes.getInt(base + 24) - seen) * 8L
        var at = base + 28
        for (i in accents.indices) {
            val count = byte(at++)
            accents[i] = CharArray(count) { bytes.getChar(at + 2 * it) }
            at += 2 * count
        }
        costs = ByteArray(size)
        for (cost in 0..254) {
            val from = bytes.getChar(at + 2 * cost).code
            val to = bytes.getChar(at + 2 * cost + 2).code
            costs.fill(cost.toByte(), from, to)
        }
        costs.fill(255.toByte(), bytes.getChar(at + 510).code, size)
        letterCosts = at + 512
    }

    private fun byte(at: Int): Int = bytes.get(at).toInt() and 0xFF

    /** The cost of a word without looking at its neighbours. */
    internal fun cost(word: Int): Float = (costs[word].toInt() and 0xFF) * COST_STEP

    /** How unusual a letter is after two others, all from 1 to 26, or 0 for the edge of a word. */
    internal fun letterCost(first: Int, second: Int, letter: Int): Float =
        byte(letterCosts + (first * 27 + second) * 27 + letter) * COST_STEP

    /** One key press in the tree of all words. The positions are 0 if there is nothing. */
    internal class Node {
        var letter = 0
        var cost = 0f
        var words = 0
        var children = 0
        var next = 0
    }

    /** Reads the node at `at`. A node without siblings has the cost of its parent. */
    internal fun read(at: Int, alone: Boolean, parentCost: Float, node: Node) {
        var p = at
        val head = byte(p++)
        node.letter = head and 31
        node.next = 0
        if (head and 128 == 0) {
            node.words = p
            node.children = 0
            node.cost = commonest(p)
            if (head and 32 == 0) node.next = afterWords(p)
            return
        }
        node.cost = if (alone) parentCost else byte(p++) * COST_STEP
        if (head and 32 == 0) {
            var skip = 0
            var shift = 0
            do {
                val part = byte(p++)
                skip = skip or ((part and 127) shl shift)
                shift += 7
            } while (part > 127)
            node.next = p + skip
        }
        node.words = if (head and 64 != 0) p else 0
        node.children = if (node.words == 0) p else afterWords(p)
    }

    /** The cost of the most common of the words on the same keys. */
    private fun commonest(first: Int): Float {
        var least = cost(number(first))
        var word = nextWord(first)
        while (word != 0) {
            least = minOf(least, cost(number(word)))
            word = nextWord(word)
        }
        return least
    }

    /** Whether the children of a node are more than one, which `read` has to know. */
    internal fun isAlone(firstChild: Int): Boolean = byte(firstChild) and 32 != 0

    private fun afterWords(at: Int): Int {
        var p = at
        while (true) {
            val head = byte(p)
            p = numberAt(p) + 2
            if (head < SPELLED || head and 1 == 0) return p
        }
    }

    /** Where the number of the word at `at` is, after its spelling. */
    private fun numberAt(at: Int): Int {
        val head = byte(at)
        if (head < SPELLED) return at
        var p = at + 1
        val marks = head shr 2 and 3
        p += if (marks == 3) byte(p) + 1 else marks
        if (head shr 4 and 3 == 3) while (byte(p++) > 127) Unit
        return p
    }

    internal fun number(word: Int): Int = bytes.getChar(numberAt(word)).code
    internal fun isHidden(word: Int): Boolean = byte(word).let { it >= SPELLED && it and 2 != 0 }

    /** Whether it has exactly this word, but never suggests it. */
    internal fun hides(word: String): Boolean = find(word).let { it >= 0 && isHidden(place(it)) }

    /** The next word that the same keys spell, or 0. */
    internal fun nextWord(word: Int): Int = if (byte(word).let { it >= SPELLED && it and 1 != 0 }) numberAt(word) + 2 else 0

    /** The word at `word`, whose keys are `keys` with a as 0. */
    internal fun spell(keys: ByteArray, from: Int, length: Int, word: Int): String {
        val head = byte(word)
        val text = StringBuilder(length + 2)
        if (head < SPELLED) {
            for (i in 0 until length) text.append('a' + keys[from + i].toInt())
            return text.toString()
        }
        var p = word + 1
        var marks = head shr 2 and 3
        if (marks == 3) marks = byte(p++)
        var i = 0
        repeat(marks) {
            val mark = byte(p++)
            while (i < mark and 31) text.append('a' + keys[from + i++].toInt())
            if (mark shr 5 == APOSTROPHE) {
                text.append('\'')
            } else {
                val letter = accents[keys[from + i].toInt()][mark shr 5]
                text.append(letter)
                i += if (letter == 'ß' || letter == 'œ' || letter == 'æ') 2 else 1
            }
        }
        while (i < length) text.append('a' + keys[from + i++].toInt())
        when (head shr 4 and 3) {
            1 -> text[0] = text[0].uppercaseChar()
            2 -> return text.toString().uppercase()
            3 -> {
                var at = 0
                do {
                    val part = byte(p++)
                    for (bit in 0..6) if (part shr bit and 1 != 0) text[at + bit] = text[at + bit].uppercaseChar()
                    at += 7
                } while (part > 127)
            }
        }
        return text.toString()
    }

    /** The first word that these keys spell, or 0. */
    internal fun wordsAt(keys: ByteArray, from: Int, length: Int): Int = follow(keys, from, length)?.words ?: 0

    /** Where these keys lead, or null if no word starts with them. */
    internal fun follow(keys: ByteArray, from: Int, length: Int): Node? {
        val node = Node()
        var at = trie
        var alone = false
        for (i in from until from + length) {
            val above = node.cost
            while (true) {
                if (at == 0) return null
                read(at, alone, above, node)
                if (node.letter == keys[i].toInt()) break
                at = node.next
            }
            at = node.children
            if (at != 0) alone = isAlone(at)
        }
        return node
    }

    /** Whether the list has exactly this word, with its capitals and accents. */
    fun contains(word: String): Boolean = find(word) >= 0

    /** The number of exactly this word, or -1. */
    internal fun find(word: String): Int {
        val keys = keysOf(word) ?: return -1
        if (keys.isEmpty() || keys.length > LONGEST) return -1
        val path = ByteArray(keys.length) { (keys[it] - 'a').toByte() }
        var at = wordsAt(path, 0, path.size)
        while (at != 0) {
            if (spell(path, 0, path.size, at) == word) return number(at)
            at = nextWord(at)
        }
        return -1
    }

    /**
     * Whether `word` is one that is too rare to suggest, but no mistake either. The answer is wrongly yes for one word
     * in a hundred.
     */
    internal fun hasSeen(word: String): Boolean {
        var hash = -0x340d631b7bdddcdbL
        for (letter in word) hash = (hash xor letter.code.toLong()) * 0x100000001b3L
        val first = hash and 0x7FFFFFFF
        val second = (hash ushr 33) or 1
        for (i in 0 until 6) {
            val bit = (first + i * second) % seenBits
            if (byte(seen + (bit shr 3).toInt()) shr (bit and 7).toInt() and 1 == 0) return false
        }
        return true
    }

    /** Where each word is, found by walking through all of them once. */
    private val places: IntArray by lazy {
        val found = IntArray(size)
        val node = Node()
        fun visit(first: Int) {
            var at = first
            val alone = first != trie && isAlone(first)
            while (at != 0) {
                read(at, alone, 0f, node)
                val next = node.next
                val children = node.children
                var word = node.words
                while (word != 0) {
                    found[number(word)] = word
                    word = nextWord(word)
                }
                if (children != 0) visit(children)
                at = next
            }
        }
        visit(trie)
        found
    }

    internal fun place(number: Int): Int = places[number]

    /** Writes the keys of the word at `word` to `keys` and returns how many they are. */
    internal fun keysTo(word: Int, keys: ByteArray, from: Int): Int {
        val node = Node()
        var at = trie
        var alone = false
        var length = 0
        while (true) {
            read(at, alone, 0f, node)
            if (node.next != 0 && word >= node.next) {
                at = node.next
                continue
            }
            keys[from + length++] = node.letter.toByte()
            if (node.words != 0 && (node.children == 0 || word < node.children)) return length
            at = node.children
            alone = isAlone(at)
        }
    }

    /** The word at `word`. */
    internal fun text(word: Int): String {
        val keys = ByteArray(LONGEST)
        return spell(keys, 0, keysTo(word, keys, 0), word)
    }

    private val followers: IntArray by lazy {
        val starts = IntArray(size + 1)
        var at = followersStart
        for (i in starts.indices) {
            starts[i] = at
            var length = 0
            var shift = 0
            do {
                val part = byte(at++)
                length = length or ((part and 127) shl shift)
                shift += 7
            } while (part > 127)
            at += length
        }
        starts
    }

    /** Calls `use` with the number and cost of every word that is known to follow `word`, or to begin a sentence if -1. */
    internal inline fun forFollowers(word: Int, use: (Int, Float) -> Unit) {
        var at = followers[word + 1]
        var length = 0
        var shift = 0
        do {
            val part = byte(at++)
            length = length or ((part and 127) shl shift)
            shift += 7
        } while (part > 127)
        val end = at + length
        var number = -1
        while (at < end) {
            var entry = 0
            shift = 0
            do {
                val part = byte(at++)
                entry = entry or ((part and 127) shl shift)
                shift += 7
            } while (part > 127)
            number += 1 + (entry shr 4)
            use(number, (entry and 15) * FOLLOWER_STEP)
        }
    }
}
