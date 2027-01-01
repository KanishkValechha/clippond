package app.clippond.keyboard.settings

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import app.clippond.keyboard.KeyboardPreview
import app.clippond.keyboard.keys.Arrangement
import app.clippond.keyboard.keys.Language
import app.clippond.keyboard.setup.KeyboardStatus
import app.clippond.keyboard.setup.KeyboardOffer
import app.clippond.keyboard.setup.OfferCard
import app.clippond.keyboard.setup.SetupScreen
import app.clippond.settings.LicenceScreen
import app.clippond.settings.LicencesScreen
import app.clippond.ui.ClippondTheme
import com.github.takahirom.roborazzi.captureRoboImage
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TestName
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** What setup and the keyboard's settings look like, and that they change what they say. */
@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w360dp-h740dp-xhdpi")
class KeyboardScreensTest {
    @get:Rule val compose = createComposeRule()
    @get:Rule val test = TestName()

    private var now by mutableStateOf(
        KeyboardSettings(languages = listOf(Language.ENGLISH, Language.GERMAN, Language.POLISH)),
    )
    private val calls = mutableListOf<String>()
    private val act = PageActions(
        change = { now = now.it() },
        reset = { calls += "reset" },
        open = { calls += "open $it" },
        setUp = { calls += "set up" },
        takePhoto = { false },
        removePhoto = { now = now.copy(photo = false) },
        eraseClips = { calls += "erase clips" },
        learnedWords = { listOf("Clippond", "Kiezspaziergang", "tschakka") },
        forget = { calls += "forget $it" },
        forgetAll = { calls += "forget all" },
        preview = { settings, onTap -> KeyboardPreview(settings, onTap = onTap) },
    )

    private fun show(dark: Boolean = false, screen: @Composable () -> Unit) {
        compose.setContent { ClippondTheme(dark, screen) }
    }

    private fun showPage(page: KeyboardPage, dark: Boolean = false, inUse: Boolean = true) =
        show(dark) { KeyboardPageScreen(page, now, inUse, act) { calls += "back" } }

    private fun picture(name: String = test.methodName) =
        compose.onRoot().captureRoboImage("src/test/screenshots/keyboard-${name.replace(' ', '-')}.png")

    private fun largeText() = RuntimeEnvironment.setFontScale(2f)

    @Test
    fun setup() {
        show { SetupScreen(KeyboardStatus(enabled = false, chosen = false), true, { calls += "list" }, {}, {}) }
        picture()
        compose.onNodeWithText("Choose keyboard").assertIsNotEnabled()
        compose.onNodeWithText("Open the list").performScrollTo().performClick()
        assertEquals(listOf("list"), calls)
    }

    @Test
    fun `setup second step dark`() {
        val status = KeyboardStatus(enabled = true, chosen = false)
        show(dark = true) { SetupScreen(status, true, {}, { calls += "choose" }, {}) }
        picture()
        compose.onNodeWithText("Choose keyboard").performClick()
        assertEquals(listOf("choose"), calls)
    }

    @Test
    fun `setup done`() {
        show { SetupScreen(KeyboardStatus(enabled = true, chosen = true), true, {}, {}, {}) }
        picture()
    }

    @Test
    fun `setup large text`() {
        largeText()
        show { SetupScreen(KeyboardStatus(enabled = false, chosen = false), true, {}, {}, {}) }
        picture()
    }

    @Test
    fun main() {
        show { KeyboardSettingsScreen(now, true, act) {} }
        picture()
        compose.onNodeWithText("Touch").performClick()
        compose.onNodeWithText("Reset to defaults").performScrollTo().performClick()
        assertEquals("it asks first", listOf("open TOUCH"), calls)
        compose.onNodeWithText("Reset").performClick()
        assertEquals(listOf("open TOUCH", "reset"), calls)
    }

    @Test
    fun `main not in use dark`() {
        show(dark = true) { KeyboardSettingsScreen(now, false, act) {} }
        picture()
    }

    @Test
    fun `main large text`() {
        largeText()
        show { KeyboardSettingsScreen(now, true, act) {} }
        picture()
    }

    @Test
    fun search() {
        show { KeyboardSettingsScreen(now, true, act) {} }
        compose.onNodeWithText("Search settings").performTextInput("photo")
        picture()
        compose.onNodeWithText("Search settings").performTextInput(" border")
        compose.onNodeWithText("Nothing found. Try another word.").assertExists()
        compose.onNodeWithContentDescription("Clear search").performClick()
        compose.onNodeWithText("Search settings").performTextInput("borders")
        compose.onNodeWithText("Key borders").performClick()
        assertFalse(now.keyBorders)
    }

    @Test
    fun languages() {
        showPage(KeyboardPage.LANGUAGES)
        picture()
        compose.onNodeWithContentDescription("Letters for English: QWERTY").performClick()
        compose.onNodeWithText("Dvorak").performClick()
        assertEquals(Arrangement.DVORAK, now.arrangements[Language.ENGLISH])
        compose.onNodeWithContentDescription("Move or remove Deutsch").performClick()
        compose.onNodeWithText("Move up").performClick()
        compose.onNodeWithContentDescription("Move or remove Polski").performClick()
        compose.onNodeWithText("Remove").performClick()
        assertEquals(listOf(Language.GERMAN, Language.ENGLISH), now.languages)
    }

    @Test
    fun `languages large text`() {
        largeText()
        showPage(KeyboardPage.LANGUAGES)
        picture()
    }

    @Test
    fun `add language`() {
        showPage(KeyboardPage.ADD_LANGUAGE)
        picture()
        compose.onNodeWithText("Français").performClick()
        assertEquals(Language.FRENCH, now.languages.last())
        assertEquals(listOf("back"), calls)
    }

    @Test
    fun look() {
        showPage(KeyboardPage.LOOK)
        picture()
        compose.onNodeWithText("Theme").performClick()
        compose.onNodeWithContentDescription("Pink").performScrollTo().performClick()
        compose.onNodeWithText("Left hand").performScrollTo().performClick()
        assertEquals(listOf("open THEMES"), calls)
        assertEquals(Accent.PINK to Shape.LEFT, now.accent to now.shape)
    }

    /** The preview follows the phone, so the phone is dark here too. */
    @Test
    @Config(qualifiers = "+night")
    fun `look dark further down`() {
        now = now.copy(photo = true, accent = Accent.GREEN)
        showPage(KeyboardPage.LOOK, dark = true)
        compose.onNodeWithText("Number row").performScrollTo()
        picture()
    }

    @Test
    fun `look large text`() {
        largeText()
        showPage(KeyboardPage.LOOK)
        picture()
    }

    @Test
    fun typing() {
        showPage(KeyboardPage.TYPING)
        picture()
        compose.onNodeWithText("Suggestions").performClick()
        compose.onNodeWithText("Suggest the next word").assertIsNotEnabled()
        assertFalse(now.suggestions)
    }

    @Test
    fun shortcuts() {
        now = now.copy(shortcuts = mapOf("omw" to "On my way!", "brb" to "Be right back"))
        showPage(KeyboardPage.SHORTCUTS)
        picture()
        compose.onNodeWithText("Add").assertIsNotEnabled()
        compose.onNodeWithText("Short text").performTextInput("A dr")
        compose.onNodeWithText("Long text").performTextInput("1 Some Street")
        compose.onNodeWithText("Add").performClick()
        compose.onNodeWithContentDescription("Remove brb").performScrollTo().performClick()
        assertEquals(mapOf("omw" to "On my way!", "adr" to "1 Some Street"), now.shortcuts)
    }

    @Test
    fun touch() {
        showPage(KeyboardPage.TOUCH)
        picture()
    }

    @Test
    fun `touch further down`() {
        showPage(KeyboardPage.TOUCH)
        compose.onNodeWithText("Slide on delete").performScrollTo()
        picture()
    }

    @Test
    fun `touch large text`() {
        largeText()
        showPage(KeyboardPage.TOUCH)
        picture()
    }

    @Test
    fun toolbar() {
        showPage(KeyboardPage.TOOLBAR)
        picture()
        compose.onNodeWithText("Undo").performScrollTo().performClick()
        assertEquals(Tool.UNDO, now.tools.last())
    }

    @Test
    fun `dragging a handle moves the row`() {
        showPage(KeyboardPage.TOOLBAR)
        val before = now.tools
        compose.onRoot().performTouchInput {
            // The handle of the first row, over one and a half rows of 57 dp.
            down(Offset(44.dp.toPx(), 92.dp.toPx()))
            repeat(17) { moveBy(Offset(0f, 5.dp.toPx())) }
            up()
        }
        assertEquals(before.moved(before.first(), 1), now.tools)
    }

    @Test
    fun clipboard() {
        showPage(KeyboardPage.CLIPBOARD)
        picture()
        compose.onNodeWithText("Erase history").performScrollTo().performClick()
        assertEquals("it asks first", emptyList<String>(), calls)
        compose.onNodeWithText("Erase").performClick()
        assertEquals(listOf("erase clips"), calls)
    }

    @Test
    fun emoji() {
        showPage(KeyboardPage.EMOJI, inUse = false)
        picture()
        compose.onNodeWithContentDescription("Medium dark").performClick()
        assertEquals(4, now.skinTone)
    }

    @Test
    fun `privacy dark`() {
        showPage(KeyboardPage.PRIVACY, dark = true)
        picture()
    }

    @Test
    fun `learned words`() {
        showPage(KeyboardPage.LEARNED_WORDS)
        picture()
        compose.onNodeWithContentDescription("Remove tschakka").performClick()
        compose.onNodeWithText("tschakka").assertDoesNotExist()
        assertEquals(listOf("forget tschakka"), calls)
    }

    @Test
    fun offers() {
        show { OfferCard(KeyboardOffer.SWITCH_BACK, { calls += "back" }, { calls += "no" }) }
        picture()
        compose.onNodeWithText("Switch back").performClick()
        compose.onNodeWithText("No thanks").performClick()
        assertEquals(listOf("back", "no"), calls)
    }

    @Test
    fun licences() {
        show { LicencesScreen({ calls += it }, {}) }
        picture()
        compose.onNodeWithText("Rust libraries").performClick()
        assertEquals(listOf("licences/used/Rust libraries.txt"), calls)
    }

    @Test
    fun licence() {
        show { LicenceScreen("licences/used/Rust libraries.txt") {} }
        picture()
    }
}
