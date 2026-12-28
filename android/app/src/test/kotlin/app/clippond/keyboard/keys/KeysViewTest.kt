package app.clippond.keyboard.keys

import android.app.Activity
import android.os.Looper
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import app.clippond.keyboard.Nobody
import app.clippond.keyboard.look.colorsFor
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
        override fun delete(wholeWord: Boolean): Boolean {
            deletes++
            return left-- > 0
        }
    }
    private val colors = colorsFor(context, settings)
    private val keys = KeyPad(context, settings, colors, AboveKeys(context, colors, 1f), target).apply {
        start(Field(), Language.ENGLISH)
        resize(1000f, 400f)
    }

    private fun touch(action: Int, x: Float, y: Float) {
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
    fun `lifting a finger that holds the space bar takes the language that is lit`() {
        touch(MotionEvent.ACTION_DOWN, 350f, 350f)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofSeconds(1))
        touch(MotionEvent.ACTION_UP, 350f, 350f)
        assertEquals(listOf(Language.ENGLISH), used)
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
}
