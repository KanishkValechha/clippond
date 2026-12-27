package app.clippond.keyboard

import android.app.Activity
import android.graphics.Rect
import android.os.Looper
import android.view.ViewGroup.LayoutParams
import app.clippond.keyboard.bar.Bar
import app.clippond.keyboard.keys.AboveKeys
import app.clippond.keyboard.keys.KeyPad
import app.clippond.keyboard.keys.Language
import app.clippond.keyboard.look.colorsFor
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.settings.Shape
import app.clippond.keyboard.typing.Field
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
class KeyboardFrameTest {
    private val context = Robolectric.buildActivity(Activity::class.java).setup().get()

    /** Where a floating keyboard is, if somebody has put it at this part of the width. */
    private fun leftAndRight(part: Float): Pair<Int, Int> {
        val settings = KeyboardSettings(languages = listOf(Language.ENGLISH), shape = Shape.FLOATING)
        val colors = colorsFor(context, settings)
        val keys = KeyPad(context, settings, colors, AboveKeys(context, colors, 1f), Nobody)
        val frame = KeyboardFrame(
            context, settings, colors, keys, Bar(context, colors, settings.tools, Nobody), null, FloatingPlace(x = part),
        ) {}
        keys.start(Field(), Language.ENGLISH)
        context.setContentView(frame, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        shadowOf(Looper.getMainLooper()).idle()
        val bounds = Rect().also(frame::bounds)
        return bounds.left to frame.width - bounds.right
    }

    @Test
    @Config(qualifiers = "ar-ldrtl-w360dp-h740dp-xhdpi")
    fun `on a phone in Arabic a floating keyboard goes from edge to edge as well`() {
        assertEquals(0, leftAndRight(0f).first)
        assertEquals(0, leftAndRight(1f).second)
        leftAndRight(0.5f).let { (left, right) -> assertEquals(left.toFloat(), right.toFloat(), 1f) }
    }
}
