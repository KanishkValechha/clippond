package app.clippond.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import app.clippond.device
import app.clippond.home.HomeActions
import app.clippond.home.HomeScreen
import app.clippond.keyboard.setup.KeyboardOffer
import app.clippond.pairing.EnterCodeScreen
import app.clippond.pairing.LinkScreen
import app.clippond.pairing.PairedScreen
import app.clippond.pairing.PairingProgress
import app.clippond.rust.LinkAddress
import app.clippond.rust.Reach
import app.clippond.rust.Delivery
import app.clippond.rust.DeviceState
import app.clippond.rust.Notice
import app.clippond.rust.NoticeKind
import app.clippond.rust.PairingAttempt
import app.clippond.rust.PairingError
import app.clippond.rust.Unreachable
import app.clippond.rust.Way
import app.clippond.sent
import app.clippond.settings.SettingsScreen
import app.clippond.sync.Arrival
import app.clippond.view
import com.github.takahirom.roborazzi.captureRoboImage
import kotlinx.coroutines.flow.MutableSharedFlow
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TestName
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** What the screens look like. `recordRoborazziDebug` makes the pictures anew. */
@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w360dp-h740dp-xhdpi")
class ScreensTest {
    @get:Rule val compose = createComposeRule()
    @get:Rule val test = TestName()

    private val arrivals = MutableSharedFlow<Arrival>(extraBufferCapacity = 1)
    private val calls = mutableListOf<String>()
    private val actions = HomeActions(
        scan = { calls += "scan" },
        enterCode = { calls += "enter" },
        settings = { calls += "settings" },
        sendClipboard = { calls += "send" },
        setPaused = { calls += "paused $it" },
        getLastClip = { calls += "get $it" },
        remove = { device, introduced -> calls += "remove $device $introduced" },
        dismiss = { calls += "dismiss $it" },
        acceptKeyboard = { calls += "add $it" },
        dismissKeyboard = { calls += "no $it" },
    )
    private val mac = device("MacBook Air")
    private val away = device("Office PC", DeviceState.NOT_REACHABLE, Unreachable.NOT_RUNNING)
    private val busy = view(
        mac,
        away,
        last = sent(mac to Delivery.OnClipboard, away to Delivery.Waiting),
        notices = listOf(Notice(7u, 0u, NoticeKind.DeviceAdded("x", "Office PC", "MacBook Air", mac.id), 0u)),
    )

    private fun show(dark: Boolean = false, screen: @Composable () -> Unit) {
        compose.setContent { ClippondTheme(dark, screen) }
    }

    private fun picture() =
        compose.onRoot().captureRoboImage("src/test/screenshots/${test.methodName.replace(' ', '-')}.png")

    @Test
    fun welcome() {
        show { HomeScreen(view(), KeyboardOffer.NONE, arrivals, actions) }
        picture()
    }

    @Test
    fun home() {
        show { HomeScreen(busy, KeyboardOffer.NONE, arrivals, actions) }
        picture()
        compose.onNodeWithText("Send clipboard").performClick()
        compose.onNodeWithText("Sync").performClick()
        compose.onNodeWithText("Dismiss").performClick()
        assertEquals(listOf("send", "paused true", "dismiss 7"), calls)
    }

    @Test
    fun `home dark`() {
        show(dark = true) { HomeScreen(busy, KeyboardOffer.NONE, arrivals, actions) }
        picture()
    }

    @Test
    fun `home large text`() {
        RuntimeEnvironment.setFontScale(2f)
        show { HomeScreen(view(mac, away), KeyboardOffer.NONE, arrivals, actions) }
        picture()
    }

    @Test
    fun `home opened device`() {
        show { HomeScreen(view(away), KeyboardOffer.NONE, arrivals, actions) }
        compose.onNodeWithText("Office PC").performClick()
        picture()
        compose.onNodeWithText("Remove").performClick()
        assertEquals("it asks first", emptyList<String>(), calls)
    }

    @Test
    fun `home offers Hinglish`() {
        show { HomeScreen(view(mac), KeyboardOffer.HINGLISH, arrivals, actions) }
        picture()
        compose.onNodeWithText("Add").performClick()
        compose.onNodeWithText("No thanks").performClick()
        assertEquals(listOf("add HINGLISH", "no HINGLISH"), calls)
    }

    @Test
    fun `a second tap before the card goes still means that card`() {
        var offer by mutableStateOf(KeyboardOffer.HINGLISH)
        show { HomeScreen(view(mac), offer, arrivals, actions) }
        compose.mainClock.autoAdvance = false
        compose.onNodeWithText("Add").performClick()
        offer = KeyboardOffer.NONE
        compose.onNodeWithText("Add").performClick()
        assertEquals(listOf("add HINGLISH", "add HINGLISH"), calls)
    }

    @Test
    fun `home offers Hinglish dark`() {
        show(dark = true) { HomeScreen(view(mac), KeyboardOffer.HINGLISH, arrivals, actions) }
        picture()
    }

    @Test
    fun `home offers the keyboard`() {
        show { HomeScreen(view(mac), KeyboardOffer.SET_UP, arrivals, actions) }
        picture()
        compose.onNodeWithText("Set up").performClick()
        compose.onNodeWithText("No thanks").performClick()
        assertEquals(listOf("add SET_UP", "no SET_UP"), calls)
    }

    @Test
    fun link() {
        val addresses = listOf(
            LinkAddress("8.8.4.4:48653", Reach.INTERNET),
            LinkAddress("100.64.0.1:48653", Reach.VPN),
            LinkAddress("192.168.1.4:48653", Reach.LOCAL),
        )
        show { LinkScreen(addresses, {}, {}) }
        picture()
    }

    @Test
    fun `enter code`() {
        show { EnterCodeScreen({}, { _, _ -> }, {}) }
        picture()
    }

    @Test
    fun `pairing failed`() {
        show { PairingProgress(PairingAttempt.Failed(PairingError.UNREACHABLE)) {} }
        picture()
    }

    @Test
    fun paired() {
        show { PairedScreen(view(mac), mac.id, MutableSharedFlow(), KeyboardOffer.SET_UP, {}, {}, {}) }
        picture()
    }

    @Test
    fun `settings dark`() {
        show(dark = true) { SettingsScreen(view(mac), false, {}, {}, {}, {}) }
        picture()
    }

    @Test
    fun `paired large text`() {
        RuntimeEnvironment.setFontScale(2f)
        show { PairedScreen(view(mac), mac.id, MutableSharedFlow(), KeyboardOffer.SET_UP, {}, {}, {}) }
        picture()
    }

    @Test
    fun `settings large text`() {
        RuntimeEnvironment.setFontScale(2f)
        show { SettingsScreen(view(mac), false, {}, {}, {}, {}) }
        picture()
    }

    @Test
    fun `last clip is asked for and says what became of it`() {
        val older = device("MacBook Air", hasOlderClip = true)
        show { HomeScreen(view(older), KeyboardOffer.NONE, arrivals, actions) }
        compose.onNodeWithText("MacBook Air").performClick()
        compose.onNodeWithText("Get last clip").performClick()
        compose.onNodeWithText("The last clip is on its way…").assertExists()
        compose.mainClock.advanceTimeBy(31_000)
        compose.onNodeWithText("It didn’t come. Try again.").assertExists()
        compose.onNodeWithText("Get last clip").performClick()
        arrivals.tryEmit(Arrival(older.id, Way.HERE))
        compose.onNodeWithText("The last clip is here now.").assertExists()
        assertEquals(List(2) { "get ${older.id}" }, calls)
    }
}
