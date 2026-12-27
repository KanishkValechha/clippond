package app.clippond.keyboard.stickers

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.pinch
import app.clippond.ui.ClippondTheme
import com.github.takahirom.roborazzi.captureRoboImage
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w360dp-h740dp-xhdpi")
class StickerEditorTest {
    @get:Rule val compose = createComposeRule()

    private val cut = Cut(face(600, 400))
    private var saved = 0

    private fun show(dark: Boolean = false) =
        compose.setContent { ClippondTheme(dark) { StickerEditor(cut, false, {}, { saved++ }) } }

    private fun picture(name: String) = compose.onRoot().captureRoboImage("src/test/screenshots/$name.png")

    private val area get() = compose.onNodeWithContentDescription("Picture for the sticker")

    @Test
    fun `round with text`() {
        show()
        compose.onNodeWithText("Round").performClick()
        compose.onNodeWithText("Text on the sticker (optional)").performTextInput("Good morning")
        picture("stickers-editor")
        compose.onNodeWithText("Save").performClick()
        assertEquals("Good morning" to 1, cut.text to saved)
    }

    @Test
    fun `an outline is drawn with one finger`() {
        show(dark = true)
        compose.onNodeWithText("Cut out").performClick()
        area.performTouchInput {
            val points = (0..40).map { center + Offset(cos(it * PI / 20).toFloat(), sin(it * PI / 20).toFloat()) * (width * 0.25f) }
            down(points.first())
            points.drop(1).forEach { moveTo(it) }
            up()
        }
        assertTrue(cut.outline.size > 30)
        picture("stickers-editor-outline-dark")
        // A tap or two fingers leave it alone.
        val before = cut.outline
        area.performTouchInput { down(center); up() }
        area.performTouchInput { pinch(center - Offset(20f, 0f), center - Offset(150f, 0f), center + Offset(20f, 0f), center + Offset(150f, 0f)) }
        assertEquals(before, cut.outline)
        assertTrue(cut.zoom > 1.5f)
    }

    @Test
    @Config(qualifiers = "w740dp-h360dp-land-xhdpi")
    fun landscape() {
        show()
        picture("stickers-editor-landscape")
    }

    /** What a tall keyboard leaves of a phone on its side. */
    @Test
    @Config(qualifiers = "w740dp-h90dp-land-xhdpi")
    fun `little room`() {
        RuntimeEnvironment.setFontScale(2f)
        show()
        compose.onNodeWithText("Text on the sticker (optional)").performTextInput("Good morning")
        picture("stickers-editor-little-room")
        compose.onNodeWithText("Good morning").assertIsDisplayed()
    }

    @Test
    fun `large text`() {
        RuntimeEnvironment.setFontScale(2f)
        show()
        picture("stickers-editor-large-text")
    }
}
