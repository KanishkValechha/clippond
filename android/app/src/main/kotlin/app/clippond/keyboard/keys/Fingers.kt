package app.clippond.keyboard.keys

import kotlin.math.abs
import kotlin.math.hypot

/** What the fingers did, for whoever types and draws. */
interface FingerListener {
    /** A key goes down. `again` is a finger that slid here, which needs no new vibration. */
    fun onDown(key: PlacedKey, again: Boolean)
    /** No key is down any more, whether something was typed or not. */
    fun onLetGo()
    /** `x` and `y` say where the finger went down. */
    fun onTap(key: PlacedKey, x: Float, y: Float)
    fun onShiftDown()
    /** `used` says that something was typed while it was held. */
    fun onShiftUp(used: Boolean)
    /** Delete once, or again and again while it is held. `times` counts from 0. */
    fun onDelete(times: Int)
    /** False if there is nothing to show for this key. */
    fun onLongPress(key: PlacedKey): Boolean
    /** The finger that opened the choices of a long press moves, then lifts. */
    fun onChoiceMove(x: Float, y: Float)
    fun onChoiceDone()
    fun onCursor(steps: Int)
    /** So many words before the cursor are marked, and go when the finger lifts. */
    fun onDeleteWords(words: Int)
    fun onDeleteWordsDone()
    /** The finger went down on "?123" and on to a sign there. */
    fun onPeek(page: Page)
    fun onPeekDone()
    /** x and y in turn, in pixels, from the start. Called again as the line grows. */
    fun onSwipe(path: Path)
    fun onSwipeDone(path: Path)
    fun onCancel()
}

/** Runs something later. Tests do it with a clock of their own. */
interface Later {
    fun run(afterMs: Long, what: () -> Unit)
    fun cancel()
}

/** The line that a finger drew. */
class Path {
    var points = FloatArray(256)
        private set
    var size = 0
        private set
    var length = 0f
        private set

    fun clear() {
        size = 0
        length = 0f
    }

    fun add(x: Float, y: Float) {
        if (size >= 2) length += hypot(x - points[size - 2], y - points[size - 1])
        if (size + 2 > points.size) points = points.copyOf(points.size * 2)
        points[size++] = x
        points[size++] = y
    }
}

class FingerSettings(
    val longPressMs: Long,
    val swipe: Boolean,
    val slideOnSpace: Boolean,
    val slideOnDelete: Boolean,
)

/**
 * Makes sense of the fingers on the keys. A second finger that comes down types the key
 * of the first, so that fast typing with two thumbs loses nothing.
 */
class Fingers(private val listener: FingerListener, private val later: Later) {
    var boardOrNull: Board? = null
    var board: Board
        get() = boardOrNull!!
        set(new) {
            boardOrNull = new
        }
    var settings = FingerSettings(300, swipe = false, slideOnSpace = true, slideOnDelete = true)

    private enum class Doing { KEY, CHOOSING, CURSOR, WORDS, SWIPE, SHIFT, NOTHING }

    private inner class Finger(val id: Int, val startX: Float, val startY: Float, var key: PlacedKey) {
        var doing = Doing.KEY
        var typedWhileHeld = false
        var steps = 0
        var peeking = false
        val moved get() = key !== first
        val first = key
    }

    private val fingers = ArrayList<Finger>()
    private val path = Path()

    /** Whether the user is in the middle of something, so that the keys should not change under them. */
    val busy get() = fingers.isNotEmpty()

    fun down(id: Int, x: Float, y: Float) {
        // A palm or a second thumb while a word is being drawn or a choice made.
        if (fingers.any { it.doing == Doing.SWIPE || it.doing == Doing.CHOOSING || it.doing == Doing.CURSOR }) return
        fingers.toList().forEach { if (it.doing == Doing.KEY) finish(it) }
        fingers.filter { it.doing == Doing.SHIFT }.forEach { it.typedWhileHeld = true }

        val key = board.at(x, y)
        val finger = Finger(id, x, y, key)
        fingers += finger
        path.clear()
        path.add(x, y)
        listener.onDown(key, again = false)
        when (key.key.does) {
            Does.Shift -> {
                finger.doing = Doing.SHIFT
                listener.onShiftDown()
            }
            Does.Delete -> {
                listener.onDelete(0)
                repeatDelete(finger, 1)
            }
            else -> waitForLongPress(finger)
        }
    }

    fun move(id: Int, x: Float, y: Float) {
        val finger = fingers.firstOrNull { it.id == id } ?: return
        when (finger.doing) {
            Doing.KEY -> slide(finger, x, y)
            Doing.CHOOSING -> listener.onChoiceMove(x, y)
            Doing.CURSOR -> {
                val steps = ((x - finger.startX) / (board.letterWidth * CURSOR_STEP)).toInt()
                if (steps != finger.steps) listener.onCursor(steps - finger.steps)
                finger.steps = steps
            }
            Doing.WORDS -> {
                val words = ((finger.startX - x) / (board.letterWidth * WORD_STEP)).toInt().coerceAtLeast(0)
                if (words != finger.steps) listener.onDeleteWords(words)
                finger.steps = words
            }
            Doing.SWIPE -> {
                path.add(x, y)
                listener.onSwipe(path)
            }
            Doing.SHIFT, Doing.NOTHING -> Unit
        }
    }

    /** Where a finger lifts. What is drawn or slid goes on to there, but a key or a choice has been picked before. */
    fun lastPoint(id: Int, x: Float, y: Float) {
        val finger = fingers.firstOrNull { it.id == id } ?: return
        when (finger.doing) {
            Doing.SWIPE -> path.add(x, y)
            Doing.CURSOR, Doing.WORDS -> move(id, x, y)
            Doing.KEY -> when (finger.key.key.does) {
                Does.Space -> if (settings.slideOnSpace) move(id, x, y)
                Does.Delete -> move(id, x, y)
                else -> Unit
            }
            Doing.CHOOSING, Doing.SHIFT, Doing.NOTHING -> Unit
        }
    }

    fun up(id: Int) {
        val finger = fingers.firstOrNull { it.id == id } ?: return
        finish(finger)
    }

    fun cancel() {
        later.cancel()
        fingers.clear()
        listener.onCancel()
    }

    private fun finish(finger: Finger) {
        later.cancel()
        fingers -= finger
        listener.onLetGo()
        when (finger.doing) {
            // Delete has done its work while the finger was down.
            Doing.KEY -> if (finger.key.key.does != Does.Delete) {
                val (x, y) = if (finger.moved) finger.key.centerX to finger.key.centerY else finger.startX to finger.startY
                listener.onTap(finger.key, x, y)
            }
            Doing.CHOOSING -> listener.onChoiceDone()
            Doing.WORDS -> listener.onDeleteWordsDone()
            Doing.SWIPE -> listener.onSwipeDone(path)
            Doing.SHIFT -> listener.onShiftUp(finger.typedWhileHeld)
            Doing.CURSOR, Doing.NOTHING -> Unit
        }
        if (finger.peeking) listener.onPeekDone()
    }

    private fun slide(finger: Finger, x: Float, y: Float) {
        val dx = x - finger.startX
        val width = board.letterWidth
        val does = finger.key.key.does
        when {
            does == Does.Space && settings.slideOnSpace -> if (abs(dx) > width * SLIDE_START) {
                later.cancel()
                finger.doing = Doing.CURSOR
                listener.onLetGo()
                // It may already have gone some way, and this may be all we hear of it.
                move(finger.id, x, y)
            }
            does == Does.Delete -> if (settings.slideOnDelete && dx < -width * SLIDE_START) {
                later.cancel()
                finger.doing = Doing.WORDS
                move(finger.id, x, y)
            }
            does is Does.Show && !finger.peeking && !finger.key.has(x, y) && does.page != Page.LETTERS -> {
                finger.peeking = true
                listener.onPeek(does.page)
                goTo(finger, x, y)
            }
            settings.swipe && finger.first.key.isLetter && !finger.peeking && fingers.size == 1 -> {
                path.add(x, y)
                if (!finger.first.has(x, y) && hypot(dx, y - finger.startY) > width * SWIPE_START) {
                    later.cancel()
                    finger.doing = Doing.SWIPE
                    listener.onLetGo()
                    listener.onSwipe(path)
                }
            }
            !finger.key.has(x, y) && finger.key.distance(x, y) > square(width * STICKY) -> goTo(finger, x, y)
        }
    }

    private fun goTo(finger: Finger, x: Float, y: Float) {
        val key = board.at(x, y)
        if (key == finger.key) return
        finger.key = key
        later.cancel()
        if (key.key.does == Does.Delete || key.key.does == Does.Shift) {
            // Sliding there by accident must not delete anything.
            finger.doing = Doing.NOTHING
            listener.onLetGo()
            return
        }
        listener.onDown(key, again = true)
        waitForLongPress(finger)
    }

    private fun waitForLongPress(finger: Finger) = later.run(settings.longPressMs) {
        if (finger in fingers && finger.doing == Doing.KEY && listener.onLongPress(finger.key)) {
            finger.doing = Doing.CHOOSING
        }
    }

    private fun repeatDelete(finger: Finger, times: Int) {
        val wait = if (times == 1) REPEAT_AFTER_MS else if (times < FAST_AFTER) REPEAT_MS else REPEAT_WORDS_MS
        later.run(wait) {
            // Deleting may have changed the field, and that lets go of all keys.
            if (finger !in fingers) return@run
            listener.onDelete(times)
            repeatDelete(finger, times + 1)
        }
    }

    private fun square(x: Float) = x * x

    companion object {
        /** From here on, holding delete removes whole words. */
        const val FAST_AFTER = 22
        private const val REPEAT_AFTER_MS = 380L
        private const val REPEAT_MS = 48L
        private const val REPEAT_WORDS_MS = 160L

        // In widths of a letter key
        private const val SLIDE_START = 0.5f
        private const val SWIPE_START = 0.75f
        private const val CURSOR_STEP = 0.3f
        private const val WORD_STEP = 0.8f
        private const val STICKY = 0.12f
    }
}
