package app.clippond.keyboard.words

import kotlin.math.exp
import kotlin.math.ln
import kotlin.math.max

/**
 * Decides whether the best word should replace an unknown one. A wrong correction annoys far more than a missing one.
 *
 * All facts are costs as in [Touches], or counts of letters. The weights come from a logistic regression over some
 * 35 000 unknown words of the simulated typist, where a spoiled word counted four times as much as a missed one. The
 * result is the log-odds that the correction is right.
 */
internal object Sureness {
    /** `others` are the scores of the other words, `offCentre` is how badly the touches hit the keys typed. */
    fun of(best: String, score: Float, others: Collection<Float>, typed: String, asTyped: Float, offCentre: Float): Float {
        var rivals = 0f
        for (other in others) rivals += exp(score - other)
        val longer = best.count { it.isLetter() } - typed.count { it.isLetter() }
        return BASE +
            LEAD * (asTyped - score).coerceIn(-10f, 15f) +
            RIVALS * ln(max(rivals, 0.0025f)).coerceAtMost(3f) +
            WORD * score +
            OFF_CENTRE * offCentre / typed.length +
            LENGTH * typed.length +
            (if (longer > 0) LONGER else if (longer < 0) SHORTER else 0f) +
            (if (typed.length == 2) TWO_LETTERS else 0f) +
            (if (' ' in best) TWO_WORDS else 0f)
    }

    private const val BASE = 2.6f
    private const val LEAD = 0.3f
    private const val RIVALS = -0.87f
    private const val WORD = -0.31f
    private const val OFF_CENTRE = 0.67f
    private const val LENGTH = 0.28f
    private const val LONGER = 1.9f
    private const val SHORTER = -1.2f
    private const val TWO_LETTERS = -1.1f
    private const val TWO_WORDS = -4.2f

    /** How sure is sure enough. */
    const val ENOUGH = 2.25f
}
