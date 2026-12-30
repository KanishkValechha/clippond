package app.clippond.keyboard.keys

import kotlin.math.abs

/** Turns the way of a finger from `fromX` into steps of the cursor. */
class CursorSlide(private var fromX: Float, private var at: Long) {
    /** How long the finger takes for the way of one step, evened out over the last few. */
    private var pace = SLOW_MS

    /** Whether the cursor was asked to move at all. */
    var began = false
        private set

    /**
     * The steps since the last call, to the left if negative. Each needs the same way from where
     * the last one was made. So a finger that trembles moves nothing, and one that turns
     * round takes the cursor with it at once.
     */
    fun stepsTo(x: Float, time: Long, letterWidth: Float): Int {
        val width = letterWidth * STEP
        val count = ((x - fromX) / width).toInt()
        if (count == 0) return 0
        val newPace = ((time - at).toFloat() / abs(count)).coerceIn(FASTEST_MS, SLOW_MS)
        fromX += count * width
        at = time
        began = true
        var characters = 0
        repeat(abs(count)) {
            pace += (newPace - pace) / 4
            // Only a slide that is quick for a while goes further, or a short one would overshoot.
            characters += (QUICK_MS / pace).toInt().coerceAtLeast(1)
        }
        return if (count < 0) -characters else characters
    }

    private companion object {
        /** In widths of a letter key. */
        const val STEP = 0.3f
        const val SLOW_MS = 48f
        /** At this pace a step is one character, at half of it two. */
        const val QUICK_MS = 24f
        const val FASTEST_MS = 6f
    }
}
