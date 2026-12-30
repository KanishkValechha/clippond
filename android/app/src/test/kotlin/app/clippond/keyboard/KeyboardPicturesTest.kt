package app.clippond.keyboard

import android.app.Activity
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup.LayoutParams
import android.widget.FrameLayout
import androidx.core.view.drawToBitmap
import app.clippond.R
import app.clippond.keyboard.bar.Bar
import app.clippond.keyboard.keys.AboveKeys
import app.clippond.keyboard.keys.Arrangement
import app.clippond.keyboard.keys.KeyPad
import app.clippond.keyboard.keys.Language
import app.clippond.keyboard.keys.Page
import app.clippond.keyboard.look.colorsFor
import app.clippond.keyboard.settings.Accent
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.settings.Shape
import app.clippond.keyboard.settings.Theme
import app.clippond.keyboard.settings.Tool
import app.clippond.keyboard.typing.Enter
import app.clippond.keyboard.typing.Field
import app.clippond.keyboard.typing.FieldKind
import app.clippond.keyboard.typing.Offer
import app.clippond.keyboard.typing.Shift
import com.github.takahirom.roborazzi.captureRoboImage
import java.time.Duration
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** What the keys and the bar look like. `recordRoborazziDebug` makes the pictures anew. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(qualifiers = "w360dp-h740dp-xhdpi")
class KeyboardPicturesTest {
    private val context = Robolectric.buildActivity(Activity::class.java).setup().get().apply { setTheme(R.style.Theme_Clippond) }
    private val plain = KeyboardSettings(languages = listOf(Language.ENGLISH))
    private val severalLanguages = plain.copy(languages = listOf(Language.ENGLISH, Language.GERMAN))

    private fun frame(settings: KeyboardSettings): Pair<KeyboardFrame, KeyPad> {
        val colors = colorsFor(context, settings)
        val keys = KeyPad(context, settings, colors, AboveKeys(context, colors, settings.textSize / 100f), Nobody)
        val bar = Bar(context, colors, settings.tools, Nobody)
        return KeyboardFrame(context, settings, colors, keys, bar, null, FloatingPlace()) {} to keys
    }

    private fun picture(
        name: String,
        settings: KeyboardSettings = plain,
        field: Field = Field(),
        page: Page? = null,
        shift: Shift = Shift.OFF,
        /** The finger rests there, in letters from the left. */
        holds: Float? = null,
        bar: Bar.() -> Unit = {},
    ) {
        val (frame, keys) = frame(settings)
        keys.start(field, settings.languages.first())
        keys.setShift(shift)
        page?.let(keys::show)
        frame.bar.bar()
        // Only in a window do the words find their place.
        context.setContentView(frame, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        shadowOf(Looper.getMainLooper()).idle()
        frame.viewTreeObserver.dispatchOnPreDraw()
        holds?.let {
            val down = MotionEvent.obtain(0, 0, MotionEvent.ACTION_DOWN, keys.view.width * it / 10, keys.view.height - 20f, 0)
            keys.view.onTouchEvent(down)
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofSeconds(1))
        }
        frame.drawToBitmap().captureRoboImage("src/test/screenshots/keys-$name.png")
    }

    @Test fun light() = picture("light", shift = Shift.ON)
    @Test fun dark() = picture("dark", plain.copy(theme = Theme.DARK))
    @Test fun black() = picture("black", plain.copy(theme = Theme.BLACK, accent = Accent.GREEN))
    @Test fun contrast() = picture("contrast", plain.copy(theme = Theme.CONTRAST), shift = Shift.LOCKED)
    @Test fun withoutBorders() = picture("no-borders", plain.copy(keyBorders = false, hints = false))
    @Test fun numberRow() = picture("number-row", plain.copy(numberRow = true))
    @Test fun symbols() = picture("symbols", page = Page.SYMBOLS)
    @Test fun editing() = picture("editing", page = Page.EDIT)
    @Test fun numbers() = picture("numbers", field = Field(FieldKind.NUMBER, Enter.DONE))
    @Test fun pin() = picture("pin", field = Field(FieldKind.NUMBER, Enter.DONE, isPin = true))
    @Test fun phone() = picture("phone", field = Field(FieldKind.PHONE, Enter.DONE))
    @Test fun email() = picture("email", field = Field(FieldKind.EMAIL, Enter.NEXT))
    @Test fun password() = picture("password", field = Field(FieldKind.PASSWORD, Enter.GO))
    @Test fun oneHand() = picture("one-hand", plain.copy(shape = Shape.RIGHT))
    @Test fun split() = picture("split", plain.copy(shape = Shape.SPLIT))
    @Test fun azerty() = picture(
        "french", plain.copy(languages = listOf(Language.FRENCH), arrangements = mapOf(Language.FRENCH to Arrangement.AZERTY)),
    )
    @Test fun russian() = picture("russian", plain.copy(languages = listOf(Language.RUSSIAN), theme = Theme.DARK))

    @Config(qualifiers = "w740dp-h360dp-land-xhdpi")
    @Test fun landscape() = picture("landscape", plain.copy(shape = Shape.SPLIT))

    @Test fun movingTheCursor() = picture("cursor", holds = 5f)
    @Test fun choosingALanguage() = picture("languages", severalLanguages, holds = 3f)
    /** The narrowest menu with the most names, and the largest ones. */
    @Test fun choosingOneOfAllLanguages() =
        picture("languages-all", plain.copy(languages = Language.entries, shape = Shape.LEFT, textSize = 150), holds = 3f)

    @Test fun words() = picture("words") { offer(Offer(listOf("hello", "help", "held"), typed = "helo", correction = "hello", forWord = true)) }
    @Test fun hinglish() = picture("hinglish", plain.copy(languages = listOf(Language.ENGLISH, Language.HINGLISH))) {
        offer(Offer(listOf("nahi", "nahin", "abhi"), typed = "nahu", correction = "nahi", forWord = true))
    }
    @Test fun copied() = picture("copied", plain.copy(theme = Theme.DARK)) { offerCopied("A made-up address, 12 Example Street") }

    @Test fun forgetting() = picture("forget") {
        offer(Offer(listOf("extraordinarily", "extraordinary")))
        val word = ArrayList<View>().also { findViewsWithText(it, "extraordinarily", View.FIND_VIEWS_WITH_TEXT) }.single()
        word.performLongClick()
    }

    /** Or the keys would be behind Android's buttons after a change of the settings. */
    @Test
    fun `a new keyboard asks for the place of Android's buttons`() {
        var asked = false
        val window = object : FrameLayout(context) {
            @Deprecated("Android calls this one")
            override fun requestFitSystemWindows() {
                asked = true
            }
        }
        context.setContentView(window)
        window.addView(frame(plain).first)
        assertTrue(asked)
    }

    /** Every tool there is, as somebody may want them all. */
    @Test fun allTools() = picture("all-tools", plain.copy(tools = Tool.entries))

    @Test fun allToolsAndACopy() = picture("all-tools-copied", plain.copy(tools = Tool.entries)) { offerCopied("made-up") }

    @Config(qualifiers = "w280dp-h600dp-xhdpi")
    @Test fun narrow() = picture("narrow", plain.copy(textSize = 130))
}
