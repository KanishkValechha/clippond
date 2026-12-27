package app.clippond.keyboard.words

import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sqrt

/** More touches than any word in a list has letters. */
internal const val MOST_TOUCHES = LONGEST + 8

/**
 * What each touch may have meant, as costs: -ln of how likely it is, compared with hitting the middle of the key.
 * The other mistakes have costs of the same kind, tuned with the simulated typist in the tests.
 */
internal class Touches {
    var count = 0
        private set
    val letters = IntArray(MOST_TOUCHES)
    private val meaning = FloatArray(MOST_TOUCHES * LETTERS)

    /** The cost of a touch that should not be there. */
    val extra = FloatArray(MOST_TOUCHES)

    /** The cost of a touch if it was meant for the space bar. */
    val space = FloatArray(MOST_TOUCHES)

    fun clear() {
        count = 0
    }

    /** Adds a touch on a key with the letter `letter`, from 0. False if there are too many. */
    fun add(letter: Int, x: Float, y: Float, map: LetterKeys): Boolean {
        if (count == MOST_TOUCHES) return false
        letters[count] = letter
        map.costs(letter, x, y, meaning, count * LETTERS)
        extra[count] = when {
            count == 0 -> EXTRA_FIRST
            letter == letters[count - 1] -> EXTRA_REPEATED
            map.areNeighbours(letter, letters[count - 1]) -> EXTRA_NEIGHBOUR
            else -> EXTRA
        }
        if (count > 0 && map.areNeighbours(letter, letters[count - 1])) {
            extra[count - 1] = min(extra[count - 1], EXTRA_NEIGHBOUR)
        }
        space[count] = map.spaceCost(y)
        count++
        return true
    }

    fun cost(touch: Int, letter: Int): Float = meaning[touch * LETTERS + letter]

    /** How far from the middle of the keys all touches were. */
    fun asTyped(): Float {
        var sum = 0f
        for (i in 0 until count) sum += cost(i, letters[i])
        return sum
    }

    companion object {
        const val EXTRA = 7.5f
        const val EXTRA_FIRST = 8f
        const val EXTRA_NEIGHBOUR = 5.5f
        const val EXTRA_REPEATED = 3.5f
        const val MISSING = 5.2f
        const val MISSING_FIRST = 7.5f
        const val MISSING_REPEATED = 2f
        const val SWAPPED = 4f
    }
}

/** The letter map with every key reduced to the letter from a to z that it spells. */
internal class LetterKeys(map: LetterMap) {
    private val all = map.letters
    private val letter = IntArray(map.letters.size)
    private val x = map.x
    private val y = map.y
    private val middle = IntArray(LETTERS) { -1 }

    init {
        for (i in letter.indices) {
            val keys = if (map.letters[i] < 0x10000) keysOf(map.letters[i].toChar()) else null
            letter[i] = if (keys?.length == 1) keys[0] - 'a' else -1
            if (keys != null && map.letters[i].toChar().lowercaseChar() == keys[0]) middle[letter[i]] = i
        }
    }

    /** Accented letters that have a key of their own. In a swipe they are letters 26, 27 and so on. */
    val accented: CharArray = all.filter { it < 0x10000 && keysOf(it.toChar())?.length == 1 && it.toChar().lowercaseChar() !in 'a'..'z' }
        .map { it.toChar().lowercaseChar() }.take(MOST_ACCENTED).toCharArray()
    private val accentedAt = IntArray(accented.size) { i -> all.indexOfFirst { it.toChar().lowercaseChar() == accented[i] } }

    /** The letter from a to z under each of `accented`. */
    val accentedOn = IntArray(accented.size) { keysOf(accented[it])!![0] - 'a' }

    private fun place(key: Int): Int = if (key < LETTERS) middle[key] else accentedAt.getOrElse(key - LETTERS) { -1 }

    fun has(key: Int): Boolean = place(key) >= 0
    fun x(key: Int): Float = x[place(key)]
    fun y(key: Int): Float = y[place(key)]

    fun areNeighbours(a: Int, b: Int): Boolean =
        has(a) && has(b) && abs(x(a) - x(b)) < 1.3f && abs(y(a) - y(b)) < 1.3f

    /** Whether the letter has a key of its own, such as ü on a German keyboard. */
    fun hasOwn(letter: Char): Boolean = letter.lowercaseChar().code in all

    fun spaceCost(touchY: Float): Float {
        if (touchY.isNaN()) return ANY
        val off = (SPACE_ROW - touchY) / SPREAD_Y
        return off * off / 2
    }

    fun costs(typed: Int, touchX: Float, touchY: Float, into: FloatArray, from: Int) {
        val known = !touchX.isNaN() && !touchY.isNaN()
        for (l in 0 until LETTERS) into[from + l] = if (confused(typed, l)) SOUNDS_ALIKE else ANY
        into[from + typed] = 0f
        if (!known && !has(typed)) return
        val atX = if (known) touchX else x(typed)
        // Thumbs land a little low.
        val atY = if (known) touchY - LOW else y(typed)
        if (known) into[from + typed] = ANY
        for (i in letter.indices) {
            val l = letter[i]
            if (l < 0) continue
            val dx = (atX - x[i]) / SPREAD_X
            val dy = (atY - y[i]) / SPREAD_Y
            val distance = sqrt(dx * dx + dy * dy)
            // Straight on from there, as people miss by a lot more often than a bell curve says.
            val cost = if (distance < FAR) distance * distance / 2 else FAR * distance - FAR * FAR / 2
            if (cost < into[from + l]) into[from + l] = cost
        }
        // The key that was hit is on the screen, so it can never be unlikely.
        into[from + typed] = min(into[from + typed], MISSED)
    }

    companion object {
        const val MOST_ACCENTED = 8
        private const val SPREAD_X = 0.32f
        private const val SPREAD_Y = 0.34f
        private const val LOW = 0.05f
        private const val SPACE_ROW = 3.5f
        private const val FAR = 2.6f
        private const val ANY = 9f
        private const val SOUNDS_ALIKE = 6f
        private const val MISSED = 3f

        /** Letters that people mix up because they sound alike, not because the keys are close. */
        private val ALIKE = arrayOf("aeiou", "iy", "cks", "sz", "vw", "bp", "dt", "gj", "kq", "mn")

        private fun confused(a: Int, b: Int): Boolean =
            ALIKE.any { group -> group.indexOf('a' + a) >= 0 && group.indexOf('a' + b) >= 0 }
    }
}

/** Compares the touches with words, one letter after the other, so that words with the same start share the work. */
internal class Alignment(private val touches: Touches) {
    private val width = MOST_TOUCHES + 1
    private val rows = FloatArray((LONGEST + 1) * width)
    private val letters = IntArray(LONGEST + 1)
    private var skipped = 0
    private var count = 0

    /** Starts over with all touches but the first `skip`. */
    fun start(skip: Int = 0) {
        skipped = skip
        count = touches.count - skip
        rows[0] = 0f
        for (i in 1..count) rows[i] = rows[i - 1] + touches.extra[skip + i - 1]
    }

    /** Adds `letter` as letter number `length`, from 1. Returns the least that any continuation can cost. */
    fun press(length: Int, letter: Int): Float {
        letters[length] = letter
        val row = length * width
        val above = row - width
        val before = if (length > 1) letters[length - 1] else -1
        val missing = when {
            length == 1 -> Touches.MISSING_FIRST
            letter == before -> Touches.MISSING_REPEATED
            else -> Touches.MISSING
        }
        var left = rows[above] + missing
        rows[row] = left
        var least = left
        for (i in 1..count) {
            var cost = min(rows[above + i - 1] + touches.cost(skipped + i - 1, letter), rows[above + i] + missing)
            cost = min(cost, left + touches.extra[skipped + i - 1])
            if (before >= 0 && i > 1) {
                val swapped = rows[above - width + i - 2] + Touches.SWAPPED +
                    touches.cost(skipped + i - 2, letter) + touches.cost(skipped + i - 1, before)
                cost = min(cost, swapped)
            }
            rows[row + i] = cost
            left = cost
            if (cost < least) least = cost
        }
        return least
    }

    /** The cost if the word ends after `length` letters. */
    fun whole(length: Int): Float = rows[length * width + count]
}
