package app.clippond.keyboard.clips

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import app.clippond.keyboard.look.Colors
import app.clippond.keyboard.look.KeyboardTheme
import app.clippond.keyboard.panel.PanelSearch
import com.github.takahirom.roborazzi.captureRoboImage
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TestName
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w800dp-h740dp-xhdpi")
class ClipsPanelTest {
    @get:Rule val compose = createComposeRule()
    @get:Rule val test = TestName()

    private val minute = 60_000L
    private val now = 100_000 * minute
    private val search = PanelSearch()
    private val calls = mutableListOf<String>()
    private val actions = ClipsActions(
        paste = { calls += "paste ${it.id}" },
        copy = { calls += "copy ${it.id}" },
        share = { calls += "share ${it.id}" },
        makeSticker = { calls += "sticker ${it.id}" },
        pin = { calls += "pin ${it.id}" },
        delete = { calls += "delete ${it.id}" },
        undo = { calls += "undo" },
        forgetDeleted = { calls += "forget" },
        clear = { calls += "clear, keep pinned $it" },
        filter = { calls += "filter $it" },
        more = { calls += "more" },
        turnOn = {
            calls += "turn on"
            state = state.copy(keeps = true)
        },
    )

    private fun clip(id: Long, text: String, age: Long, device: String? = null, pinned: Boolean = false) =
        SavedClip(id, if (isLink(text)) Kind.LINK else Kind.TEXT, text, null, device, now - age * minute, pinned, null)

    private fun image(id: Long, color: Long, width: Int, height: Int, age: Long, device: String? = null): SavedClip {
        val file = picture(color.toInt(), width, height)
        return SavedClip(
            id, Kind.IMAGE, "", SavedImage(file, "image/png", file, width, height), device, now - age * minute, false, null,
        )
    }

    private val clips = listOf(
        clip(1, "Meet at the north entrance at 18:30, then we walk over together", 0, "MacBook Air"),
        image(2, 0xFF2E7D5B, 400, 260, 3),
        clip(3, "https://example.com/trains/timetable?from=here&to=there", 12),
        clip(4, "12 Harbour Street\nSecond floor\nRing twice\nAsk for the blue folder\nand sign for it", 65, "MacBook Air", true),
        clip(5, "Thanks!", 60 * 26),
        clip(6, "4711", 60 * 24 * 4, ""),
    )
    private var state by mutableStateOf(ClipsState(clips = clips, sync = "Sends to MacBook Air", pinned = 1))

    private val light = Colors(
        dark = false, background = 0xFFE9EBEF.toInt(), key = -1, other = 0xFFD3D7DE.toInt(),
        pressed = 0xFFC2C7D0.toInt(), ink = 0xFF1C1D20.toInt(), quiet = 0xFF5B5E66.toInt(),
        accent = 0xFF1F5FD6.toInt(), onAccent = -1,
    )
    private val dark = Colors(
        dark = true, background = 0xFF1B1C1F.toInt(), key = 0xFF34363B.toInt(), other = 0xFF26282C.toInt(),
        pressed = 0xFF4A4D54.toInt(), ink = 0xFFE6E7EA.toInt(), quiet = 0xFFA9ACB4.toInt(),
        accent = 0xFF9DBEFF.toInt(), onAccent = 0xFF062B6B.toInt(),
    )

    private fun show(colors: Colors = light, width: Int = 360, height: Int = 280, letters: Float = 1f) {
        // Read here, as nothing waits for another thread.
        thumbnails.evictAll()
        state.clips.orEmpty().mapNotNull { it.image?.thumbnail }.forEach(::loadThumbnail)
        compose.setContent {
            val density = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(density.density, letters)) {
                KeyboardTheme(colors) {
                    Box(Modifier.width(width.dp).height(height.dp).testTag("panel")) {
                        ClipsPanel(state, search, actions, now = now)
                    }
                }
            }
        }
    }

    private fun picture() = compose.onNodeWithTag("panel")
        .captureRoboImage("src/test/screenshots/clips-${test.methodName.replace(' ', '-')}.png")

    private fun card(text: String) = compose.onNodeWithText(text, substring = true)

    @Test
    fun light() {
        show()
        picture()
    }

    @Test
    fun dark() {
        show(dark)
        picture()
    }

    @Test
    fun `large text`() {
        show(letters = 2f)
        picture()
    }

    @Test
    fun `one handed`() {
        show(width = 280)
        picture()
    }

    @Test
    fun landscape() {
        show(dark, width = 800, height = 200)
        picture()
    }

    @Test
    fun opened() {
        show()
        card("Meet at").performTouchInput { longClick() }
        picture()
        compose.onNodeWithContentDescription("Pin").performClick()
        assertEquals(listOf("pin 1"), calls)
        compose.onNodeWithContentDescription("Share").assertDoesNotExist()
    }

    @Test
    fun `opened image`() {
        show(dark, width = 280, letters = 2f)
        compose.onNodeWithContentDescription("Image, 400 × 260").performTouchInput { longClick() }
        picture()
        compose.onNodeWithContentDescription("Make sticker").performClick()
        assertEquals(listOf("sticker 2"), calls)
    }

    @Test
    fun `opened while searching`() {
        search.start()
        show(width = 280, height = 130)
        card("Meet at").performTouchInput { longClick() }
        picture()
        compose.onNodeWithContentDescription("Delete").assertHasClickAction().performClick()
        assertEquals(listOf("delete 1"), calls)
    }

    @Test
    fun searching() {
        search.start()
        search.text = "e"
        show(height = 130)
        picture()
        card("Meet at").performClick()
        assertEquals(listOf("paste 1"), calls)
        assertEquals(false, search.active)
    }

    @Test
    fun `searching large text`() {
        search.start()
        show(dark, height = 130, letters = 2f)
        picture()
    }

    @Test
    fun `nothing found`() {
        search.start()
        search.text = "zebra"
        state = state.copy(clips = emptyList())
        show(height = 130)
        picture()
    }

    @Test
    fun empty() {
        state = ClipsState(clips = emptyList(), sync = "No devices yet")
        show()
        picture()
    }

    @Test
    fun `nothing pinned`() {
        state = state.copy(clips = emptyList(), filter = Filter.PINNED)
        show(dark)
        picture()
    }

    @Test
    fun off() {
        state = state.copy(clips = emptyList(), keeps = false)
        show()
        picture()
        compose.onNodeWithText("Turn on").performClick()
        assertEquals(listOf("turn on"), calls)
    }

    @Test
    fun `off, with nothing of the chosen kind`() {
        state = state.copy(clips = emptyList(), keeps = false)
        show()
        val off = "The history is off. New clips aren’t kept."
        val nothing = mapOf(
            Filter.TEXT to "No text yet",
            Filter.LINKS to "No links yet",
            Filter.IMAGES to "No images yet",
            Filter.PINNED to "Nothing pinned yet",
        )
        for ((filter, text) in nothing) {
            state = state.copy(filter = filter, keeps = false)
            compose.onNodeWithText(off).assertIsDisplayed()
            compose.onNodeWithText("Turn on").performClick()
            assertEquals("$filter", listOf("turn on"), calls)
            calls.clear()
            compose.onNodeWithText(off).assertDoesNotExist()
            compose.onNodeWithText("Turn on").assertDoesNotExist()
            compose.onNodeWithText(text).assertIsDisplayed()
        }
    }

    @Test
    fun `off with old clips`() {
        state = state.copy(keeps = false)
        show()
        picture()
    }

    @Test
    fun locked() {
        state = ClipsState(unlocked = false)
        show(dark)
        picture()
    }

    @Test
    fun clearing() {
        show()
        compose.onNodeWithContentDescription("Clear all").performClick()
        picture()
        compose.onNodeWithText("Clear, but keep 1 pinned").performClick()
        assertEquals(listOf("clear, keep pinned true"), calls)
        card("Meet at").assertIsDisplayed()
    }

    @Test
    fun `clearing large text`() {
        show(dark, letters = 2f)
        compose.onNodeWithContentDescription("Clear all").performClick()
        picture()
    }

    @Test
    fun deleted() {
        state = state.copy(clips = clips.drop(1), deleted = listOf(1))
        compose.mainClock.autoAdvance = false
        show()
        compose.mainClock.advanceTimeBy(500)
        picture()
        compose.onNodeWithText("Undo").performClick()
        compose.mainClock.advanceTimeBy(60_000)
        assertEquals(listOf("undo", "forget"), calls)
    }

    @Test
    fun `a tap pastes and a swipe deletes`() {
        show()
        card("Meet at").performClick()
        card("example.com").performTouchInput { swipeLeft() }
        compose.waitForIdle()
        assertEquals(listOf("paste 1", "delete 3"), calls)
    }

    @Test
    fun `everything can be done without a long press or a swipe`() {
        show()
        val node = card("Meet at").fetchSemanticsNode()
        val offers = node.config[SemanticsActions.CustomActions]
        assertEquals(listOf("Pin", "Copy", "Share", "Delete"), offers.map { it.label })
        compose.runOnIdle { offers.last().action() }
        assertEquals(listOf("delete 1"), calls)
    }
}
