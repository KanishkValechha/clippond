package app.clippond.keyboard.keys

import android.app.Activity
import android.os.Looper
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import app.clippond.keyboard.Nobody
import app.clippond.keyboard.look.colorsFor
import app.clippond.keyboard.settings.HoldSpace
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.typing.Field
import java.time.Duration
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

@RunWith(RobolectricTestRunner::class)
class KeysViewTest {
    private val context = Robolectric.buildActivity(Activity::class.java).setup().get()
    private val settings = KeyboardSettings(languages = listOf(Language.ENGLISH, Language.GERMAN))
    private val used = ArrayList<Language>()
    private var picker = 0
    private var spaces = 0
    /** How far the cursor can still go. */
    private var room = 0
    private var slidesDone = 0
    private val drawn = ArrayList<List<Float>>()
    /** How often delete finds something. */
    private var left = 0
    private var deletes = 0
    private val target = object : KeyTarget by Nobody {
        override fun swipe(path: FloatArray) {
            drawn += path.toList()
        }
        override fun use(language: Language) {
            used += language
        }
        override fun chooseKeyboard() {
            picker++
        }
        override fun space() {
            spaces++
        }
        override fun moveCursor(steps: Int) = (room > 0).also { room -= steps }
        override fun cursorDone() {
            slidesDone++
        }
        override fun delete(wholeWord: Boolean): Boolean {
            deletes++
            return left-- > 0
        }
    }
    private val colors = colorsFor(context, settings)
    private val keys = keys()

    private fun keys(settings: KeyboardSettings = this.settings, hasCursor: Boolean = true) =
        KeyPad(context, settings, colors, AboveKeys(context, colors, 1f), target).apply {
            start(Field(), Language.ENGLISH, hasCursor)
            resize(1000f, 400f)
        }

    private fun touch(action: Int, x: Float, y: Float, keys: KeyPad = this.keys) {
        val event = MotionEvent.obtain(0, 0, action, x, y, 0)
        keys.view.onTouchEvent(event)
        event.recycle()
    }

    /** Android tells of the last bit of the way only by where the finger lifts. */
    @Test
    fun `a drawn word ends where the finger lifts`() {
        touch(MotionEvent.ACTION_DOWN, 50f, 50f)
        touch(MotionEvent.ACTION_MOVE, 350f, 50f)
        touch(MotionEvent.ACTION_UP, 650f, 50f)
        assertEquals(listOf(6.5f, 0.5f), drawn.single().takeLast(2))
    }

    @Test
    fun `holding space can still offer the languages, or the keyboards if there is only one`() {
        val several = keys(settings.copy(holdSpace = HoldSpace.LANGUAGES))
        touch(MotionEvent.ACTION_DOWN, SPACE, 350f, several)
        hold(1000)
        touch(MotionEvent.ACTION_UP, SPACE, 350f, several)
        assertEquals(listOf(Language.ENGLISH), used)
        val one = keys(settings.copy(languages = listOf(Language.ENGLISH), holdSpace = HoldSpace.LANGUAGES))
        touch(MotionEvent.ACTION_DOWN, SPACE, 350f, one)
        hold(1000)
        assertEquals(1, picker)
        touch(MotionEvent.ACTION_UP, SPACE, 350f, one)
        assertEquals(0, spaces)
    }

    @Test
    fun `holding the globe offers the languages and then the other keyboards`() {
        val globe = 300f
        touch(MotionEvent.ACTION_DOWN, globe, 350f)
        hold(1000)
        touch(MotionEvent.ACTION_UP, globe, 350f)
        assertEquals(listOf(Language.ENGLISH), used)
        touch(MotionEvent.ACTION_DOWN, globe, 350f)
        hold(1000)
        assertEquals(0, picker)
        touch(MotionEvent.ACTION_MOVE, 999f, 280f)
        touch(MotionEvent.ACTION_UP, 999f, 280f)
        assertEquals(1, picker)
        assertEquals(1, used.size)
    }

    @Test
    fun `holding space is felt and dims the keys, and each step is felt while there is a way to go`() {
        room = 2
        touch(MotionEvent.ACTION_DOWN, SPACE, 350f)
        hold(1000)
        assertEquals(HapticFeedbackConstants.LONG_PRESS, felt)
        assertTrue(keys.view.alpha < 1)
        touch(MotionEvent.ACTION_MOVE, SPACE + 31, 350f)
        assertEquals(HapticFeedbackConstants.CLOCK_TICK, felt)
        touch(MotionEvent.ACTION_MOVE, SPACE + 62, 350f)
        keys.view.performHapticFeedback(HapticFeedbackConstants.CONFIRM)
        touch(MotionEvent.ACTION_MOVE, SPACE + 93, 350f)
        assertEquals(HapticFeedbackConstants.CONFIRM, felt)
        assertEquals(0, slidesDone)
        touch(MotionEvent.ACTION_UP, SPACE + 93, 350f)
        assertEquals(1, slidesDone)
        assertEquals(1f, keys.view.alpha)
        assertEquals(0, spaces + picker + used.size)
    }

    /** It can't slide. */
    @Test
    fun `TalkBack gets the languages from a long press on space and on the globe`() {
        val nodes = keys.view.accessibilityNodeProvider!!
        fun key(name: String) = (0..60).first { nodes.createAccessibilityNodeInfo(it)?.contentDescription == name }
        for (name in listOf("Space, English", "Next language")) {
            val holds = nodes.createAccessibilityNodeInfo(key(name))!!.actionList.map { it.id }
            assertTrue(AccessibilityNodeInfo.ACTION_LONG_CLICK in holds)
            nodes.performAction(key(name), AccessibilityNodeInfo.ACTION_LONG_CLICK, null)
            nodes.performAction(key("Deutsch"), AccessibilityNodeInfo.ACTION_CLICK, null)
        }
        assertEquals(listOf(Language.GERMAN, Language.GERMAN), used)
    }

    /** The search of a panel has no cursor, and some people want none at all. */
    @Test
    fun `where holding does nothing, it is a space`() {
        for (plain in listOf(keys(hasCursor = false), keys(settings.copy(holdSpace = HoldSpace.SPACE)))) {
            spaces = 0
            touch(MotionEvent.ACTION_DOWN, SPACE, 350f, plain)
            hold(1000)
            assertEquals(1f, plain.view.alpha)
            touch(MotionEvent.ACTION_UP, SPACE, 350f, plain)
            assertEquals(1, spaces)
        }
    }

    private val felt get() = shadowOf(keys.view).lastHapticFeedbackPerformed()

    private fun hold(ms: Long) = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(ms))

    @Test
    fun `holding delete with nothing to delete is felt once`() {
        touch(MotionEvent.ACTION_DOWN, 950f, 250f)
        assertEquals(HapticFeedbackConstants.KEYBOARD_TAP, felt)
        // To see whether anything comes after it.
        keys.view.performHapticFeedback(HapticFeedbackConstants.CONFIRM)
        hold(3000)
        assertEquals(HapticFeedbackConstants.CONFIRM, felt)
        // The app gets each of them all the same, as it may do something with them.
        assertTrue(deletes > 20)
        touch(MotionEvent.ACTION_UP, 950f, 250f)
    }

    @Test
    fun `holding delete is felt until nothing is left`() {
        left = 3
        touch(MotionEvent.ACTION_DOWN, 950f, 250f)
        hold(400)
        assertEquals(HapticFeedbackConstants.CLOCK_TICK, felt)
        hold(50)
        assertEquals(3, deletes)
        keys.view.performHapticFeedback(HapticFeedbackConstants.CONFIRM)
        hold(1000)
        assertEquals(HapticFeedbackConstants.CONFIRM, felt)
        assertTrue(deletes > 3)
        touch(MotionEvent.ACTION_UP, 950f, 250f)
    }

    private companion object {
        /** Somewhere on the space bar. */
        const val SPACE = 450f
    }
}
