package app.clippond.keyboard.words

import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min

/** Rows are taller than keys are wide, and a finger's path is judged by real distances. */
internal const val ROW_HEIGHT = 1.4f

/** A finger's path as points at even distances, and how badly each of them fits each letter. */
internal class SwipePath {
    private val x = FloatArray(MOST_POINTS)
    private val y = FloatArray(MOST_POINTS)
    var points = 0
        private set

    /** The distance between two points along the path. */
    var step = 0f
        private set

    private val costs = FloatArray(KEYS * MOST_POINTS)
    private val between = FloatArray(KEYS * KEYS)

    fun cost(letter: Int, point: Int): Float = costs[letter * MOST_POINTS + point]
    fun distance(a: Int, b: Int): Float = between[a * KEYS + b]

    /** False if this is no path at all. */
    fun load(path: FloatArray, keys: LetterKeys): Boolean {
        val given = path.size / 2
        if (given < 2) return false
        var length = 0f
        for (i in 1 until given) length += distance(path, i)
        if (!(length > 0f) || length > LONGEST_PATH) return false
        points = (length / SPACING).toInt().coerceIn(6, MOST_POINTS)
        step = length / (points - 1)
        spread(path, given)
        for (letter in 0 until KEYS) measure(letter, keys)
        return true
    }

    private fun distance(path: FloatArray, i: Int): Float =
        hypot(path[2 * i] - path[2 * i - 2], (path[2 * i + 1] - path[2 * i - 1]) * ROW_HEIGHT)

    private fun spread(path: FloatArray, given: Int) {
        var point = 0
        var passed = 0f
        for (i in 1 until given) {
            val length = distance(path, i)
            while (point < points && point * step <= passed + length) {
                val part = if (length > 0) (point * step - passed) / length else 0f
                x[point] = path[2 * i - 2] + part * (path[2 * i] - path[2 * i - 2])
                y[point] = (path[2 * i - 1] + part * (path[2 * i + 1] - path[2 * i - 1])) * ROW_HEIGHT
                point++
            }
            passed += length
        }
        while (point < points) {
            x[point] = path[2 * given - 2]
            y[point++] = path[2 * given - 1] * ROW_HEIGHT
        }
    }

    private fun measure(letter: Int, keys: LetterKeys) {
        val from = letter * MOST_POINTS
        if (!keys.has(letter)) {
            costs.fill(FAR_OFF, from, from + points)
            return
        }
        val keyX = keys.x(letter)
        val keyY = keys.y(letter) * ROW_HEIGHT
        for (i in 0 until points) {
            // The start and the end are where somebody looks. In between, fingers cut corners.
            val spread = if (i == 0 || i == points - 1) END_SPREAD else SPREAD
            val off = hypot(x[i] - keyX, y[i] - keyY) / spread
            costs[from + i] = min(FAR_OFF, if (off < 2.5f) off * off / 2 else 2.5f * off - 3.125f)
        }
        for (other in 0 until KEYS) {
            if (keys.has(other)) {
                between[letter * KEYS + other] = hypot(keyX - keys.x(other), keyY - keys.y(other) * ROW_HEIGHT)
            }
        }
    }

    companion object {
        private const val KEYS = LETTERS + LetterKeys.MOST_ACCENTED
        const val MOST_POINTS = 80
        private const val SPACING = 0.3f
        private const val LONGEST_PATH = 200f
        private const val END_SPREAD = 0.42f
        private const val SPREAD = 0.44f
        private const val FAR_OFF = 30f
    }
}

/**
 * Compares a path with words, letter by letter. For every point it keeps the least cost of having reached the last
 * letter there. Between two letters the finger should have gone straight, so any other length of the way costs.
 */
internal class SwipeAlignment(private val path: SwipePath) {
    private val rows = FloatArray((LONGEST + 1) * SwipePath.MOST_POINTS)
    private val letters = IntArray(LONGEST + 1)

    /** Adds `letter` as letter number `length`, from 1. Returns the least that any continuation can cost. */
    fun press(length: Int, letter: Int): Float {
        letters[length] = letter
        val row = length * SwipePath.MOST_POINTS
        val points = path.points
        if (length == 1) {
            for (i in 0 until points) rows[row + i] = path.cost(letter, i) + i * path.step * DETOUR
            return path.cost(letter, 0)
        }
        val above = row - SwipePath.MOST_POINTS
        if (letters[length - 1] == letter) {
            rows.copyInto(rows, row, above, above + points)
            return least(row, points)
        }
        val straight = path.distance(letters[length - 1], letter)
        val window = (straight / path.step).toInt()
        var detour = NEVER
        var least = NEVER
        for (i in 0 until points) {
            // From a point further back than the straight way is long.
            val back = i - window - 1
            if (back >= 0) detour = min(detour, rows[above + back] - back * path.step * DETOUR)
            var best = detour + (i * path.step - straight) * DETOUR
            for (j in max(0, i - window)..i) {
                val cost = rows[above + j] + (straight - (i - j) * path.step) * SHORTCUT
                if (cost < best) best = cost
            }
            best += path.cost(letter, i)
            rows[row + i] = best
            // The rest of the way still has to be explained by something, but any letter could do that.
            if (best < least) least = best
        }
        return least
    }

    private fun least(row: Int, points: Int): Float {
        var least = NEVER
        for (i in 0 until points) least = min(least, rows[row + i])
        return least
    }

    /** The cost if the word ends after `length` letters: the finger has to end there too. */
    fun whole(length: Int): Float {
        val row = length * SwipePath.MOST_POINTS
        val last = path.points - 1
        var least = NEVER
        for (i in 0..last) least = min(least, rows[row + i] + (last - i) * path.step * DETOUR)
        return least
    }

    private companion object {
        const val NEVER = 1e6f

        /** For each key width that the finger went too far or too short between two letters. */
        const val DETOUR = 3.5f
        const val SHORTCUT = 0.9f
    }
}
