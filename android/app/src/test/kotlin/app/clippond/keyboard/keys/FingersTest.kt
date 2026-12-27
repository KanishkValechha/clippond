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
        override fun onCursor(steps: Int) { said += "cursor $steps" }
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

    private fun board(page: Page) =
        Board.place(Boards(SETTINGS, Language.ENGLISH, Field(), "$").rows(page), 1000f, 400f)

    private fun name(key: PlacedKey) = when (val does = key.key.does) {
        is Does.Type -> does.text
        else -> does.toString()
    }

    @Before
    fun start() {
        fingers.board = board(Page.LETTERS)
        fingers.settings = FingerSettings(300, swipe = true, slideOnSpace = true, slideOnDelete = true)
    }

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
        fingers.move(0, 435f, 350f)
        fingers.up(0)
        said("cursor 1", "cursor 2", "cursor -5")
    }

    @Test
    fun `a slide counts from its first movement`() {
        fingers.down(0, 500f, 350f)
        fingers.move(0, 700f, 350f)
        fingers.up(0)
        said("cursor 6")
        fingers.down(0, 950f, 250f)
        fingers.move(0, 780f, 250f)
        fingers.up(0)
        said("delete 0", "words 2", "words gone")
        // Android may tell of the way only when the finger lifts.
        fingers.down(0, 500f, 350f)
        fingers.lastPoint(0, 700f, 350f)
        fingers.up(0)
        said("cursor 6")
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
        fingers.settings = FingerSettings(300, swipe = false, slideOnSpace = true, slideOnDelete = true)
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
