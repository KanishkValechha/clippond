package app.clippond.keyboard.keys

import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.typing.Field
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** Keys of 100 by 100 pixels, the letters from the top. */
class FingersTest {
    private val said = mutableListOf<String>()
    private val clock = object : Later {
        var time = 0L
        private var next: Pair<Long, () -> Unit>? = null
        override fun run(afterMs: Long, what: () -> Unit) {
            next = time + afterMs to what
        }
        override fun cancel() {
            next = null
        }
        fun pass(ms: Long) {
            val end = time + ms
            while (true) {
                val (at, what) = next?.takeIf { it.first <= end } ?: break
                time = at
                next = null
                what()
            }
            time = end
        }
    }
    private var offersChoices = true
    /** When something else takes the keys away. */
    private var lastDelete = -1
    private val listener: FingerListener = object : FingerListener {
        override fun onDown(key: PlacedKey, again: Boolean) = Unit
        override fun onLetGo() = Unit
        override fun onTap(key: PlacedKey, x: Float, y: Float) { said += name(key) }
        override fun onShiftDown() { said += "shift" }
        override fun onShiftUp(used: Boolean) { said += if (used) "shift used" else "shift up" }
        override fun onDelete(times: Int) {
            said += "delete $times"
            if (times == lastDelete) fingers.cancel()
        }
        override fun onLongPress(key: PlacedKey): Boolean {
            if (offersChoices) said += "hold ${name(key)}"
            return offersChoices
        }
        override fun onChoiceMove(x: Float, y: Float) { said += "choose" }
        override fun onChoiceDone() { said += "chosen" }
        override fun onCursorStart(held: Boolean) { said += if (held) "held" else "slid" }
        override fun onCursor(steps: Int) { said += "cursor $steps" }
        override fun onCursorDone() { said += "cursor done" }
        override fun onDeleteWords(words: Int) { said += "words $words" }
        override fun onDeleteWordsDone() { said += "words gone" }
        override fun onPeek(page: Page) {
            said += "peek $page"
            fingers.board = board(page)
        }
        override fun onPeekDone() { said += "back" }
        override fun onSwipe(path: Path) = Unit
        override fun onSwipeDone(path: Path) { said += "swipe ${path.size / 2 > 3}" }
        override fun onCancel() { said += "cancel" }
    }
    private val fingers: Fingers = Fingers(listener, clock)

    private fun Fingers.down(id: Int, x: Float, y: Float) = down(id, x, y, clock.time)
    private fun Fingers.move(id: Int, x: Float, y: Float) = move(id, x, y, clock.time)
    private fun Fingers.lastPoint(id: Int, x: Float, y: Float) = lastPoint(id, x, y, clock.time)

    private fun board(page: Page) =
        Board.place(Boards(SETTINGS, Language.ENGLISH, Field(), "$").rows(page), 1000f, 400f)

    private fun name(key: PlacedKey) = when (val does = key.key.does) {
        is Does.Type -> does.text
        else -> does.toString()
    }

    @Before
    fun start() {
        fingers.board = board(Page.LETTERS)
        fingers.settings = settings()
    }

    private fun settings(swipe: Boolean = true, holdOnSpace: Boolean = true, slideOnSpace: Boolean = true) =
        FingerSettings(300, swipe, holdOnSpace, slideOnSpace, slideOnDelete = true)

    private fun tap(x: Float, y: Float) {
        fingers.down(0, x, y)
        fingers.up(0)
    }

    private fun said(vararg expected: String) {
        assertEquals(expected.toList(), said)
        said.clear()
    }

    @Test
    fun `a tap types where the finger went down`() {
        tap(50f, 50f)
        // It is right at the edge, and slides a little over it.
        fingers.down(0, 99f, 50f)
        fingers.move(0, 108f, 52f)
        fingers.up(0)
        said("q", "q")
    }

    @Test
    fun `no touch falls between the keys`() {
        // The second row begins half a key further in.
        tap(5f, 150f)
        tap(995f, 150f)
        said("a", "l")
    }

    @Test
    fun `the second thumb types the key of the first`() {
        fingers.down(0, 50f, 50f)
        fingers.down(1, 150f, 50f)
        said("q")
        fingers.up(1)
        fingers.up(0)
        said("w")
    }

    @Test
    fun `shift can be held for several letters`() {
        fingers.down(0, 50f, 250f)
        fingers.down(1, 50f, 50f)
        fingers.up(1)
        fingers.up(0)
        said("shift", "q", "shift used")
        tap(50f, 250f)
        said("shift", "shift up")
    }

    @Test
    fun `holding a key offers more`() {
        fingers.down(0, 50f, 50f)
        clock.pass(299)
        said()
        clock.pass(1)
        fingers.move(0, 60f, -20f)
        fingers.up(0)
        said("hold q", "choose", "chosen")
    }

    @Test
    fun `holding a key without more still types it`() {
        offersChoices = false
        fingers.down(0, 50f, 50f)
        clock.pass(900)
        fingers.up(0)
        said("q")
    }

    @Test
    fun `delete goes on while it is held, and then by words`() {
        fingers.down(0, 950f, 250f)
        said("delete 0")
        clock.pass(379)
        said()
        clock.pass(1 + 48)
        fingers.up(0)
        said("delete 1", "delete 2")
        clock.pass(1000)
        said()

        fingers.down(0, 950f, 250f)
        clock.pass(5000)
        fingers.up(0)
        assertTrue(said.size > Fingers.FAST_AFTER)
    }

    @Test
    fun `sliding left on delete marks words`() {
        fingers.down(0, 950f, 250f)
        fingers.move(0, 890f, 250f)
        fingers.move(0, 860f, 250f)
        fingers.move(0, 780f, 250f)
        fingers.move(0, 860f, 250f)
        fingers.up(0)
        said("delete 0", "words 1", "words 2", "words 1", "words gone")
    }

    @Test
    fun `sliding on the space bar moves the cursor`() {
        fingers.down(0, 500f, 350f)
        fingers.move(0, 540f, 350f)
        said()
        fingers.move(0, 560f, 350f)
        fingers.move(0, 592f, 350f)
        clock.pass(200)
        fingers.move(0, 435f, 350f)
        fingers.up(0)
        said("slid", "cursor 1", "cursor 2", "cursor -5", "cursor done")
    }

    @Test
    fun `a finger that rests on the space bar moves the cursor from there`() {
        fingers.down(0, 500f, 350f)
        // It trembles a little before.
        fingers.move(0, 540f, 350f)
        clock.pass(300)
        said("held")
        clock.pass(2000)
        fingers.move(0, 569f, 350f)
        said()
        fingers.move(0, 571f, 340f)
        fingers.move(0, 569f, 340f)
        clock.pass(100)
        fingers.move(0, 509f, 200f)
        said("cursor 1", "cursor -2")
        // The way of the last step isn't lost if Android tells of it only now.
        clock.pass(100)
        fingers.lastPoint(0, 479f, 200f)
        fingers.up(0)
        said("cursor -1", "cursor done")
    }

    @Test
    fun `resting on the space bar and lifting types nothing`() {
        fingers.down(0, 500f, 350f)
        clock.pass(299)
        fingers.up(0)
        said("Space")
        fingers.down(0, 500f, 350f)
        clock.pass(300)
        fingers.up(0)
        said("held", "cursor done")
    }

    @Test
    fun `a thumb that rests on the space bar while the other types loses no space`() {
        fingers.down(0, 500f, 350f)
        clock.pass(400)
        fingers.down(1, 50f, 50f)
        fingers.up(0)
        fingers.up(1)
        said("held", "cursor done", "Space", "q")
        // But once it slides, the other one is a palm.
        fingers.down(0, 500f, 350f)
        clock.pass(400)
        fingers.move(0, 540f, 350f)
        fingers.down(1, 50f, 50f)
        fingers.up(1)
        fingers.up(0)
        said("held", "cursor 1", "cursor done")
    }

    @Test
    fun `letting go of shift leaves the finger on the space bar alone`() {
        fingers.down(0, 50f, 250f)
        fingers.down(1, 500f, 350f)
        clock.pass(200)
        fingers.up(0)
        clock.pass(100)
        fingers.move(1, 540f, 350f)
        fingers.up(1)
        said("shift", "shift used", "held", "cursor 1", "cursor done")
    }

    @Test
    fun `holding and sliding on the space bar are separate`() {
        fingers.settings = settings(slideOnSpace = false)
        fingers.down(0, 500f, 350f)
        fingers.move(0, 600f, 350f)
        fingers.up(0)
        said("Space")
        fingers.down(0, 500f, 350f)
        fingers.move(0, 600f, 350f)
        clock.pass(300)
        fingers.move(0, 640f, 350f)
        fingers.up(0)
        said("held", "cursor 1", "cursor done")

        fingers.settings = settings(holdOnSpace = false)
        fingers.down(0, 500f, 350f)
        clock.pass(300)
        fingers.up(0)
        said("hold Space", "chosen")
    }

    @Test
    fun `the cursor stays where it is when Android takes the touch away`() {
        fingers.down(0, 500f, 350f)
        clock.pass(300)
        fingers.cancel()
        fingers.move(0, 700f, 350f)
        fingers.up(0)
        said("held", "cursor done", "cancel")
    }

    /** How far a slide of so many pixels brings the cursor. A phone tells of it every 8 ms. */
    private fun slide(way: Int, ms: Int): Int {
        fingers.down(0, 260f, 350f)
        clock.pass(300)
        for (t in 8..ms step 8) {
            clock.pass(8)
            fingers.move(0, 260f + way * t / ms, 350f)
        }
        val steps = said.filter { it.startsWith("cursor") }.sumOf { it.removePrefix("cursor ").toInt() }
        fingers.up(0)
        said.clear()
        return steps
    }

    @Test
    fun `a quick slide goes further, but only once it has gone some way`() {
        // Pixels that no step ends at
        assertEquals(16, slide(490, 800))
        assertEquals(5, slide(155, 40))
        assertEquals(23, slide(490, 120))
    }

    @Test
    fun `a slide counts from its first movement`() {
        fingers.down(0, 500f, 350f)
        fingers.move(0, 700f, 350f)
        fingers.up(0)
        said("slid", "cursor 6", "cursor done")
        fingers.down(0, 950f, 250f)
        fingers.move(0, 780f, 250f)
        fingers.up(0)
        said("delete 0", "words 2", "words gone")
        // Android may tell of the way only when the finger lifts.
        fingers.down(0, 500f, 350f)
        fingers.lastPoint(0, 700f, 350f)
        fingers.up(0)
        said("slid", "cursor 6", "cursor done")
        fingers.down(0, 950f, 250f)
        fingers.lastPoint(0, 780f, 250f)
        fingers.up(0)
        said("delete 0", "words 2", "words gone")
        // A key stays the one that was pressed.
        fingers.down(0, 50f, 50f)
        fingers.lastPoint(0, 350f, 50f)
        fingers.up(0)
        said("q")
    }

    @Test
    fun `the letters come back however a finger from the symbols key ends`() {
        fingers.down(0, 50f, 350f)
        fingers.move(0, 950f, 250f)
        fingers.up(0)
        said("peek SYMBOLS", "back")
    }

    @Test
    fun `a line over the letters is a word`() {
        fingers.down(0, 50f, 50f)
        for (x in 60..500 step 20) fingers.move(0, x.toFloat(), 60f)
        clock.pass(1000)
        fingers.up(0)
        said("swipe true")
    }

    @Test
    fun `without swiping, a finger may slide to the right key`() {
        fingers.settings = settings(swipe = false)
        fingers.down(0, 50f, 50f)
        fingers.move(0, 150f, 50f)
        fingers.up(0)
        said("w")
        // Such as delete, where it would do harm.
        fingers.down(0, 800f, 250f)
        fingers.move(0, 960f, 250f)
        fingers.up(0)
        said()
    }

    @Test
    fun `sliding from the symbols key types one sign and comes back`() {
        fingers.down(0, 50f, 350f)
        fingers.move(0, 50f, 150f)
        fingers.up(0)
        said("peek SYMBOLS", "@", "back")
        fingers.board = board(Page.LETTERS)
        tap(50f, 350f)
        said("Show(page=SYMBOLS)")
    }

    @Test
    fun `nothing happens after Android takes the touch away`() {
        fingers.down(0, 950f, 250f)
        fingers.cancel()
        clock.pass(5000)
        fingers.up(0)
        said("delete 0", "cancel")
    }

    private companion object {
        val SETTINGS = KeyboardSettings(languages = listOf(Language.ENGLISH))
    }

    @Test
    fun `a held delete ends when the field does`() {
        lastDelete = 2
        val delete = fingers.board.keys.first { it.key.does == Does.Delete }
        fingers.down(0, delete.centerX, delete.centerY)
        clock.pass(5000)
        said("delete 0", "delete 1", "delete 2", "cancel")
    }
}
