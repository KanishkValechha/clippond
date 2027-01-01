package app.clippond.keyboard.words

import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A simulated typist writes sentences that the lists weren't made from. The floors are about a point below what the
 * engine reached, so that a change that makes typing worse shows here.
 */
class QualityTest {
    /** In percent of all words: right after correction, in the first three words, next word foreseen, swiped right. */
    private class Floor(val right: Double, val top3: Double, val next: Double, val swiped: Double)

    private val floors = mapOf(
        "en" to Floor(93.0, 97.5, 24.5, 94.0),
        "de" to Floor(94.3, 97.0, 17.0, 90.5),
        "fr" to Floor(93.8, 96.3, 23.5, 92.0),
        "es" to Floor(92.3, 97.0, 21.5, 92.5),
        "it" to Floor(93.8, 96.7, 23.5, 92.5),
        "pt" to Floor(94.2, 97.6, 27.0, 94.3),
        "hi-Latn" to Floor(91.9, 96.1, 17.5, 89.3),
    )

    @Test
    fun `typing and swiping stay as good as they were`() {
        var typedRight = 0
        var spoiled = 0
        for ((language, floor) in floors) {
            val quality = Quality(language, TestLists.engine(language), Layouts.of(language))
            val sentences = TestLists.heldOut(language)
            quality.typing(sentences, everyKey = false)
            quality.swiping(sentences)
            println(quality.report())
            val words = quality.words.toDouble()
            check(language, "right", 100 * quality.rightAfter / words, floor.right)
            check(language, "in the first three", 100 * quality.top3 / words, floor.top3)
            check(language, "foreseen", 100 * quality.nextTop3 / words, floor.next)
            check(language, "swiped right", 100.0 * quality.swipe1 / quality.swipes, floor.swiped)
            typedRight += quality.typedRight
            spoiled += quality.spoiled
        }
        // Too rare to judge in one language with so few sentences.
        assertTrue("$spoiled of $typedRight right words were spoiled", spoiled <= 0.005 * typedRight)
    }

    private fun check(language: String, what: String, reached: Double, floor: Double) =
        assertTrue("$language: %.1f%% $what, not $floor%%".format(reached), reached >= floor)
}
