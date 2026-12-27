package app.clippond.keyboard.words

import kotlin.random.Random
import kotlin.random.asJavaRandom

/**
 * Somebody who types quickly on glass: touches are spread around the keys, by `spread` of a key, and letters go missing,
 * come twice or swap places. `slips` is how much more often that happens than to most people.
 */
class Typist(private val map: LetterMap, seed: Int, private val spread: Float = 0.25f, private val slips: Float = 1f) {
    private val random = Random(seed)
    private val gauss = random.asJavaRandom()

    /** The touches for `word`. People leave accents and apostrophes to the keyboard, except where `exact`. */
    fun type(word: String, exact: Boolean = false): List<Touch> {
        val letters = StringBuilder()
        for (c in if (exact) word else map.bare(word)) {
            val omitted = word.length > 2 && random.nextFloat() < 0.01f * slips
            if (!omitted) letters.append(c)
            if (random.nextFloat() < 0.005f * slips) letters.append(c)
        }
        for (i in 1 until letters.length) {
            if (random.nextFloat() < 0.01f * slips) {
                val c = letters[i]
                letters[i] = letters[i - 1]
                letters[i - 1] = c
                if (i == 1 && word[0].isUpperCase()) {
                    letters[0] = letters[0].uppercaseChar()
                    letters[1] = letters[1].lowercaseChar()
                }
            }
        }
        return letters.map { touch(it, exact) }
    }

    private fun touch(letter: Char, exact: Boolean): Touch {
        if (letter == '\'') return Touch(letter.code)
        // An accent without a key of its own takes a long press, and nobody misses that.
        if (exact && letter.lowercaseChar() !in 'a'..'z' && map.letters.indexOf(letter.lowercaseChar().code) < 0) {
            return Touch(letter.code)
        }
        val key = map.keyFor(letter)
        val x = map.x[key] + spread * gauss.nextGaussian().toFloat()
        val y = map.y[key] + 0.07f + spread * gauss.nextGaussian().toFloat()
        val hit = map.nearest(x, y).toChar()
        return Touch((if (letter.isUpperCase()) hit.uppercaseChar() else hit).code, x, y)
    }

    /** A finger's path over the keys of `word`, as x and y in turn. It misses the keys a little and cuts corners. */
    fun swipe(word: String): FloatArray {
        val keys = map.bare(word).map { map.keyFor(it) }.let { all -> all.filterIndexed { i, key -> i == 0 || all[i - 1] != key } }
        val xs = keys.map { map.x[it] + 0.2f * gauss.nextGaussian().toFloat() }
        val ys = keys.map { map.y[it] + 0.03f + 0.18f * gauss.nextGaussian().toFloat() }
        // Straight lines first, fast in the middle of each and slow at its ends.
        val x = ArrayList<Float>()
        val y = ArrayList<Float>()
        for (i in 1 until keys.size) {
            val length = kotlin.math.hypot(xs[i] - xs[i - 1], ys[i] - ys[i - 1])
            val steps = (4 + 4 * length).toInt()
            for (s in 0 until steps) {
                val t = s / steps.toFloat()
                val part = t * t * (3 - 2 * t)
                x += xs[i - 1] + part * (xs[i] - xs[i - 1])
                y += ys[i - 1] + part * (ys[i] - ys[i - 1])
            }
        }
        x += xs.last()
        y += ys.last()
        // Then rounder, by the average of the points around each one. Some people are hastier than others.
        val round = random.nextInt(1, 7)
        val bend = 0.12f * gauss.nextGaussian().toFloat()
        val path = FloatArray(2 * x.size)
        for (i in x.indices) {
            val reach = minOf(round, i, x.size - 1 - i)
            val around = i - reach..i + reach
            path[2 * i] = around.map { x[it] }.average().toFloat() + 0.02f * gauss.nextGaussian().toFloat()
            path[2 * i + 1] = around.map { y[it] }.average().toFloat() + 0.02f * gauss.nextGaussian().toFloat() +
                bend * kotlin.math.sin(i * 0.25f)
        }
        return path
    }
}

fun List<Touch>.text(): String = buildString { this@text.forEach { appendCodePoint(it.letter) } }
