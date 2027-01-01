package app.clippond.keyboard.themes

import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.hasAnyChild
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isSelectable
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import app.clippond.keyboard.KeyboardPreview
import app.clippond.keyboard.keys.Language
import app.clippond.keyboard.look.DUSK
import app.clippond.keyboard.look.colorsFor
import app.clippond.keyboard.settings.KeyboardPage
import app.clippond.keyboard.settings.KeyboardPageScreen
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.settings.PageActions
import app.clippond.keyboard.settings.Theme
import app.clippond.ui.ClippondTheme
import com.github.takahirom.roborazzi.captureRoboImage
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Choosing a theme and making one. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(qualifiers = "w384dp-h832dp-xhdpi")
class ThemesTest {
    @get:Rule val compose = createComposeRule()

    private var now by mutableStateOf(KeyboardSettings(languages = listOf(Language.ENGLISH), theme = Theme.BLACK))
    private var page by mutableStateOf(KeyboardPage.THEMES)
    private val act = PageActions(
        change = { now = now.it() },
        reset = {},
        open = { page = it },
        setUp = {},
        takePhoto = { false },
        removePhoto = {},
        eraseClips = {},
        learnedWords = { emptyList() },
        forget = {},
        forgetAll = {},
        preview = { settings, onTap -> KeyboardPreview(settings, onTap = onTap) },
    )

    private fun show(dark: Boolean = false) = compose.setContent {
        ClippondTheme(dark) { key(page) { KeyboardPageScreen(page, now, true, act) { page = KeyboardPage.THEMES } } }
    }

    /** It is saved a moment after the last change. */
    private fun rest() = compose.mainClock.advanceTimeBy(500)

    private fun isPart(name: String) =
        hasText(name) and SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.RadioButton)

    private fun part(name: String) = compose.onNode(isPart(name))

    private fun picture(name: String) = compose.onRoot().captureRoboImage("src/test/screenshots/$name.png")

    // As long as the page is, to see all themes.
    @Test
    @Config(qualifiers = "w384dp-h2450dp-xhdpi")
    fun `all themes`() {
        show()
        picture("keyboard-themes")
    }

    @Test
    fun `making a theme`() {
        now = now.copy(theme = Theme.DUSK)
        show(dark = true)
        compose.onNodeWithText("Customise “Dusk”").performClick()
        compose.onNode(hasScrollToIndexAction() and hasAnyChild(isSelectable())).performScrollToNode(isPart("Letters"))
        part("Letters").performClick()
        compose.onNodeWithText("Letter").performClick()
        picture("keyboard-edit-theme-dark")
    }

    @Test
    fun `starts one's own theme as a copy`() {
        show()
        compose.onNodeWithText("Customise “Black”").performClick()
        rest()
        assertEquals(KeyboardPage.EDIT_THEME, page)
        val black = colorsFor(RuntimeEnvironment.getApplication(), KeyboardSettings(theme = Theme.BLACK))
        assertEquals("My theme" to black, now.own?.let { it.name to it.colors })

        compose.onNodeWithText("Name").performTextReplacement("Night")
        rest()
        assertEquals("Night", now.own?.name)
        compose.onNodeWithContentDescription("Back").performClick()
        compose.onNodeWithText("Night").assertIsSelected()
        compose.onNodeWithText("Light").performClick()
        assertNull("it is kept, but not used", now.own)
        assertEquals(1, now.ownThemes.size)
    }

    @Test
    fun `a colour follows the phone, or stays light or dark`() {
        val context = RuntimeEnvironment.getApplication()
        fun versions() = listOf(false, true).map { colorsFor(context, now, it) }
        show()
        compose.onNode(hasScrollToIndexAction()).performScrollToNode(hasText("Blue"))
        compose.onNodeWithText("Blue").performClick()
        assertEquals(Theme.BLUE, now.theme)
        val (day, night) = versions()
        assertEquals(false to true, day.dark to night.dark)
        compose.onNodeWithText("Always dark").performClick()
        assertEquals(listOf(night, night), versions())
        compose.onNodeWithText("Always light").performClick()
        assertEquals(listOf(day, day), versions())
    }

    @Test
    fun `a tap on the keyboard leads to its settings, and undo takes back the change`() {
        now = now.withNewTheme("Mine", colorsFor(RuntimeEnvironment.getApplication(), now))
        page = KeyboardPage.EDIT_THEME
        show()
        val before = now.own!!.colors
        val keyboard = compose.onNodeWithContentDescription("Preview of the keyboard")
        keyboard.performTouchInput { click(percentOffset(0.5f, 0.08f)) }
        part("Toolbar").assertIsSelected()
        keyboard.performTouchInput { click(percentOffset(0.05f, 0.7f)) }
        part("Special keys").assertIsSelected()
        keyboard.performTouchInput { click(percentOffset(0.93f, 0.9f)) }
        part("Enter").assertIsSelected()

        val undo = compose.onNodeWithContentDescription("Undo")
        undo.assertIsNotEnabled()
        compose.onNodeWithText("Code").performTextReplacement("#ff8800")
        rest()
        assertEquals(before.copy(enter = 0xFFFF8800.toInt()), now.own?.colors)
        undo.performClick()
        rest()
        assertEquals(before, now.own?.colors)
    }

    @Test
    fun `says when letters are hard to read, and helps`() {
        val colors = colorsFor(RuntimeEnvironment.getApplication(), now)
        now = now.withNewTheme("Mine", colors.copy(ink = colors.key))
        page = KeyboardPage.EDIT_THEME
        show()
        compose.onNodeWithContentDescription("Preview of the keyboard").performTouchInput { click(percentOffset(0.5f, 0.3f)) }
        compose.onNodeWithText("Fix it").performClick()
        compose.onNodeWithText("Fix it").assertDoesNotExist()
        rest()
        assertNotEquals(colors.key, now.own?.colors?.ink)
    }

    @Test
    fun `the sliders stay in place when it says so`() {
        now = now.withNewTheme("Mine", colorsFor(RuntimeEnvironment.getApplication(), now))
        page = KeyboardPage.EDIT_THEME
        show()
        part("Letters").performClick()
        compose.onNodeWithText("Letter").performClick()
        val slider = compose.onNodeWithContentDescription("Brightness").performScrollTo()
        val before = slider.getBoundsInRoot()
        // Black letters on black keys.
        slider.performSemanticsAction(SemanticsActions.SetProgress) { it(0f) }
        compose.onNodeWithText("Fix it").assertIsDisplayed()
        assertEquals(before, slider.getBoundsInRoot())
    }

    @Test
    fun `changes can still be undone after the phone was turned`() {
        now = now.withNewTheme("One", DUSK)
        page = KeyboardPage.EDIT_THEME
        val phone = StateRestorationTester(compose)
        phone.setContent { ClippondTheme { KeyboardPageScreen(page, now, true, act) {} } }
        compose.onNodeWithContentDescription("Surprise me").performClick()
        rest()
        assertNotEquals(DUSK, now.own?.colors)
        phone.emulateSavedInstanceStateRestore()
        compose.onNodeWithContentDescription("Undo").performClick()
        rest()
        assertEquals(DUSK, now.own?.colors)
    }

    @Test
    fun `deletes only the one in use`() {
        val colors = colorsFor(RuntimeEnvironment.getApplication(), now)
        now = now.withNewTheme("Mine", colors).withNewTheme("Mine", colors)
        assertEquals(listOf("Mine", "Mine 2"), now.ownThemes.map { it.name })
        page = KeyboardPage.EDIT_THEME
        show()
        compose.onNodeWithText("Delete this theme").performScrollTo().performClick()
        compose.onNodeWithText("Erase").performClick()
        rest()
        assertEquals(listOf("Mine"), now.ownThemes.map { it.name })
        assertEquals(null to Theme.BLACK, now.ownTheme to now.theme)
        assertEquals(KeyboardPage.THEMES, page)
    }

    @Test
    fun `a deleted theme can be seen until its page has slid out`() {
        now = now.withNewTheme("Mine", colorsFor(RuntimeEnvironment.getApplication(), now))
        page = KeyboardPage.EDIT_THEME
        compose.setContent { ClippondTheme { KeyboardPageScreen(page, now, true, act) {} } }
        now = now.withoutOwn()
        rest()
        compose.onNodeWithText("Letters").performClick()
        compose.onNodeWithText("Letter").assertIsDisplayed()
        assertEquals("it doesn't come back", 0, now.ownThemes.size)
    }

    /** The page saves a moment later, and may be gone by then. */
    @Test
    fun `saving never changes another theme`() {
        val two = now.withNewTheme("First", colorsFor(RuntimeEnvironment.getApplication(), now))
            .withNewTheme("Second", colorsFor(RuntimeEnvironment.getApplication(), now))
        val late = two.save(two.ownThemes.first().copy(name = "Changed"))
        assertEquals(listOf("Changed", "Second"), late.ownThemes.map { it.name })
        assertEquals(listOf("First"), two.withoutOwn().ownThemes.map { it.name })
        assertEquals("a name is never empty", two, two.save(two.ownThemes.first().copy(name = " ")))
    }

    @Test
    fun `two colours of a background can pass each other`() {
        val (first, last) = Part.BACKGROUND.colours
        val fades = colorsFor(RuntimeEnvironment.getApplication(), KeyboardSettings(theme = Theme.SKY))
        for (colour in listOf(first, last)) {
            var colors = fades
            for (step in listOf(fades.background, fades.lower, 0xFF000000.toInt())) {
                colors = colour.set(colors, step)
                assertNotEquals(colors.background, colors.lower)
            }
        }
    }
}
