package app.clippond.keyboard.emoji

import android.app.Application
import android.view.HapticFeedbackConstants
import android.view.View
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ApplicationProvider.getApplicationContext
import app.clippond.keyboard.keys.Language
import app.clippond.keyboard.look.KeyboardTheme
import app.clippond.keyboard.look.colorsFor
import app.clippond.keyboard.panel.PanelSearch
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.settings.Theme
import app.clippond.keyboard.stickers.Sticker
import app.clippond.keyboard.stickers.StickerActions
import app.clippond.keyboard.stickers.StickerFiles
import app.clippond.keyboard.stickers.face
import app.clippond.keyboard.stickers.gif
import app.clippond.keyboard.stickers.with
import com.github.takahirom.roborazzi.captureRoboImage
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** What the panel looks like and does. `recordRoborazziDebug` makes the pictures anew. */
@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w360dp-h740dp-xhdpi")
class EmojiPanelTest {
    @get:Rule val compose = createComposeRule()
    @get:Rule val temporary = TemporaryFolder()

    private val context = getApplicationContext<Application>()
    private val calls = mutableListOf<String>()
    private val search = PanelSearch()
    /** How often delete finds something. */
    private var left = 0
    private lateinit var view: View
    private var time = 0L
    private val history = EmojiHistory(context) { time++ }
    private val book = EmojiFinder(context).run {
        runBlocking { loadNames(listOf(Language.ENGLISH)) }
        book.value!!
    }
    private val settings = KeyboardSettings(languages = listOf(Language.ENGLISH))

    private fun show(
        settings: KeyboardSettings = this.settings,
        height: Dp = 280.dp,
        private: Boolean = false,
        start: EmojiPage = EmojiPage.EMOJI,
        stickers: List<Sticker> = emptyList(),
    ) {
        compose.setContent {
            view = LocalView.current
            KeyboardTheme(colorsFor(context, settings)) {
                Box(Modifier.fillMaxWidth().height(height).background(MaterialTheme.colorScheme.background)) {
                    EmojiPanel(
                        book, history, stickers, search, settings, private,
                        EmojiActions({ calls += it }, { calls += "delete"; left-- > 0 }, { calls += "back" }),
                        StickerActions(
                            { calls += "insert ${it.mime}" },
                            { calls += "add $it" },
                            { _, on -> calls += "favourite $on" },
                            { calls += "delete" },
                            { calls += "bring back" },
                        ),
                        start = start,
                    )
                }
            }
        }
    }

    private fun use(vararg emoji: String) = runBlocking {
        history.load()
        emoji.forEach(history::used)
    }

    private fun picture(name: String) = compose.onRoot().captureRoboImage("src/test/screenshots/$name.png")

    private fun someStickers(): List<Sticker> {
        val files = StickerFiles(temporary.root, temporary.root)
        val colors = listOf(0xFFFABE28, 0xFF7ED2A0, 0xFF8FB8FF, 0xFFFF9DB0, 0xFFC9A5FF).map(Long::toInt)
        val still = colors.mapIndexed { i, color -> Sticker(files.write(face(300, 300 - 30 * i, color)), 10L - i, i < 2) }
        val moving = colors.map { Sticker(temporary.newFile("$it.gif").with(gif(color = it)), 1) }
        return still + moving
    }

    /** Pictures are read by another thread. */
    private fun waitForPictures() = repeat(5) {
        Thread.sleep(100)
        compose.waitForIdle()
    }

    @Test
    fun emoji() {
        use("🎉", "👋🏽", "😂", "❤️", "🍕")
        show()
        picture("emoji-panel")
        compose.onNodeWithContentDescription("grinning face").performClick()
        compose.onNodeWithContentDescription("Back to letters").performClick()
        compose.onNodeWithContentDescription("Delete").performTouchInput { down(center); up() }
        assertEquals(listOf("😀", "back", "delete"), calls)
        assertEquals("😀", history.recents.first())
    }

    @Test
    fun `holding delete is felt until nothing is left`() {
        show(start = EmojiPage.STICKERS)
        val felt = { shadowOf(view).lastHapticFeedbackPerformed() }
        val key = compose.onNodeWithContentDescription("Delete")
        key.performTouchInput { down(center) }
        assertEquals(HapticFeedbackConstants.KEYBOARD_TAP, felt())
        // To see whether anything comes after it.
        view.performHapticFeedback(HapticFeedbackConstants.CONFIRM)
        compose.mainClock.advanceTimeBy(1000)
        assertEquals(HapticFeedbackConstants.CONFIRM, felt())
        assertTrue(calls.size > 5)
        key.performTouchInput { up() }

        left = 3
        key.performTouchInput { down(center) }
        compose.mainClock.advanceTimeBy(500)
        assertEquals(HapticFeedbackConstants.CLOCK_TICK, felt())
        compose.mainClock.advanceTimeBy(500)
        view.performHapticFeedback(HapticFeedbackConstants.CONFIRM)
        compose.mainClock.advanceTimeBy(500)
        assertEquals(HapticFeedbackConstants.CONFIRM, felt())
        key.performTouchInput { up() }
    }

    @Test
    fun dark() {
        use("🎉", "👋🏽", "😂", "❤️", "🍕")
        show(settings.copy(theme = Theme.DARK))
        picture("emoji-panel-dark")
    }

    @Test
    @Config(qualifiers = "w280dp-h653dp-xhdpi")
    fun narrow() {
        show(settings.copy(emojiSize = 150))
        picture("emoji-panel-narrow")
    }

    @Test
    @Config(qualifiers = "w740dp-h360dp-land-xhdpi")
    fun landscape() {
        use("🎉", "😂")
        show(height = 190.dp)
        picture("emoji-panel-landscape")
    }

    @Test
    fun `large text`() {
        RuntimeEnvironment.setFontScale(2f)
        use("🎉")
        show()
        picture("emoji-panel-large-text")
    }

    @Test
    fun `a tab jumps to its group`() {
        show()
        compose.onNodeWithContentDescription("Food and drink").performClick()
        compose.waitForIdle()
        compose.onNodeWithContentDescription("Food and drink").assertIsSelected()
        compose.onNodeWithContentDescription("grapes").assertExists()
        picture("emoji-panel-food")
    }

    @Test
    fun `nothing is shown or kept in a private field`() {
        use("🎉")
        show(private = true)
        compose.onNodeWithContentDescription("Recently used").assertDoesNotExist()
        compose.onNodeWithContentDescription("grinning face").performClick()
        assertEquals(listOf("🎉"), history.recents)
    }

    @Test
    fun `skin tones open in place and are remembered`() {
        show()
        compose.onNodeWithContentDescription("People").performClick()
        compose.onNodeWithContentDescription("waving hand").performTouchInput { longClick() }
        picture("emoji-tones")
        compose.onNodeWithContentDescription("waving hand, medium skin tone").performClick()
        compose.onNodeWithContentDescription("waving hand, medium skin tone").performClick()
        assertEquals(listOf("👋🏽", "👋🏽"), calls)
    }

    @Test
    fun `two people`() {
        use("👫")
        show(settings.copy(theme = Theme.DARK))
        compose.onAllNodesWithContentDescription("woman and man holding hands").onFirst().performTouchInput { longClick() }
        picture("emoji-tones-two-people-dark")
        compose.onNodeWithContentDescription("woman and man holding hands, light skin tone, dark skin tone").performClick()
        assertEquals(listOf("👩🏻‍🤝‍👨🏿"), calls)
    }

    @Test
    fun `the tone from the settings`() {
        show(settings.copy(skinTone = 5))
        compose.onNodeWithContentDescription("People").performClick()
        compose.onNodeWithContentDescription("waving hand, dark skin tone").performClick()
        assertEquals(listOf("👋🏿"), calls)
    }

    @Test
    fun searching() {
        search.start()
        search.text = "heart"
        show(height = 130.dp)
        picture("emoji-search")
        compose.onNodeWithContentDescription("red heart").performClick()
        compose.onNodeWithContentDescription("Clear search").performClick()
        assertEquals("", search.text)
        compose.waitForIdle()
        picture("emoji-search-start")
        compose.onNodeWithContentDescription("Close search").performClick()
        assertEquals(listOf("❤️"), calls)
        assertEquals(false, search.active)
    }

    @Test
    fun `nothing found`() {
        search.start()
        search.text = "qqqqq"
        show(settings.copy(theme = Theme.DARK), height = 130.dp)
        picture("emoji-search-none-dark")
    }

    @Test
    fun faces() {
        show(start = EmojiPage.FACES)
        picture("emoji-faces")
        compose.onAllNodesWithContentDescription("Shrug").onFirst().performClick()
        assertEquals(listOf("¯\\_(ツ)_/¯"), calls)
    }

    @Test
    fun `no stickers yet`() {
        show(start = EmojiPage.STICKERS)
        picture("stickers-none")
        compose.onNodeWithText("Add stickers").performClick()
        compose.onNodeWithContentDescription("GIFs").performClick()
        compose.onNodeWithText("Add GIFs").performClick()
        assertEquals(listOf("add false", "add true"), calls)
    }

    @Test
    fun `no stickers yet, large text`() {
        RuntimeEnvironment.setFontScale(2f)
        show(settings.copy(theme = Theme.DARK), start = EmojiPage.STICKERS)
        picture("stickers-none-large-text-dark")
    }

    @Test
    fun stickers() {
        show(start = EmojiPage.STICKERS, stickers = someStickers())
        waitForPictures()
        picture("stickers-panel")
        compose.onNodeWithContentDescription("Sticker 3").performClick()
        compose.onNodeWithContentDescription("Sticker 3").performTouchInput { longClick() }
        picture("stickers-menu")
        compose.onNodeWithText("Delete").performClick()
        compose.waitForIdle()
        picture("stickers-deleted")
        compose.onNodeWithText("Undo").performClick()
        assertEquals(listOf("insert image/webp", "delete", "bring back"), calls)
    }

    @Test
    fun gifs() {
        show(settings.copy(theme = Theme.DARK), start = EmojiPage.GIFS, stickers = someStickers())
        waitForPictures()
        picture("stickers-gifs-dark")
        compose.onNodeWithContentDescription("GIF 1").performTouchInput { longClick() }
        compose.onNodeWithText("Add to favourites").performClick()
        assertEquals(listOf("favourite true"), calls)
    }
}
