package app.clippond.update

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import app.clippond.device
import app.clippond.rust.UpdateFound
import app.clippond.settings.SettingsScreen
import app.clippond.ui.ClippondTheme
import app.clippond.view
import com.github.takahirom.roborazzi.captureRoboImage
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TestName
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w360dp-h740dp-xhdpi")
class UpdateScreensTest {
    @get:Rule val compose = createComposeRule()
    @get:Rule val test = TestName()

    private val calls = mutableListOf<String>()
    private val actions = UpdateActions(
        allow = { calls += "allow $it" },
        setByItself = { calls += "by itself $it" },
        allowInstalls = { calls += "allow installs" },
        look = { calls += "look" },
        install = { calls += "install" },
        skip = { calls += "skip" },
        dismissNews = { calls += "dismiss" },
        open = { calls += "open $it" },
    )

    private fun show(dark: Boolean = false, screen: @Composable () -> Unit) {
        compose.setContent { ClippondTheme(dark, screen) }
    }

    private fun picture() =
        compose.onRoot().captureRoboImage("src/test/screenshots/${test.methodName.replace(' ', '-')}.png")

    /** Everything the card can say, one below the other. */
    @Composable
    private fun Cards(vararg views: UpdateView) = Surface {
        Column(Modifier.padding(16.dp), Arrangement.spacedBy(16.dp)) {
            views.forEach { UpdateCard(it, actions) }
        }
    }

    private val before = arrayOf(
        updates(byItself = true, mayInstall = false),
        updates(doing = Doing.Fetching(42)),
        updates(doing = Doing.Waiting),
        updates(doing = Doing.Installing),
        updates(offer = null, wasUpdated = true),
    )
    private val failed = Trouble.entries.map { updates(doing = Doing.Failed(it)) }.toTypedArray()

    @Test
    @Config(qualifiers = "w360dp-h860dp-xhdpi")
    fun `update cards`() {
        show { Cards(*before) }
        picture()
    }

    @Test
    @Config(qualifiers = "w360dp-h860dp-xhdpi")
    fun `update cards dark`() {
        show(dark = true) { Cards(*before) }
        picture()
    }

    @Test
    @Config(qualifiers = "w360dp-h1100dp-xhdpi")
    fun `update trouble`() {
        show { Cards(*failed) }
        picture()
    }

    @Test
    fun `update cards large text`() {
        RuntimeEnvironment.setFontScale(2f)
        show { Cards(updates(mayInstall = false)) }
        picture()
    }

    @Test
    fun `update settings`() {
        val looked = updates(byItself = true, offer = null, doing = Doing.Looked(UpdateFound.Newest))
        show { SettingsScreen(view(device("Mac")), true, {}, {}, {}, {}) { UpdateSettings(looked, actions) } }
        picture()
        compose.onNodeWithText("Install by itself").performClick()
        compose.onNodeWithText("Check now").performClick()
        compose.onNodeWithText("Look for new versions").performClick()
        assertEquals(listOf("by itself false", "look", "allow false"), calls)
    }

    @Test
    fun `update settings before Android allows it`() {
        val fresh = updates(byItself = true, offer = null, mayInstall = false)
        show { SettingsScreen(view(device("Mac")), true, {}, {}, {}, {}) { UpdateSettings(fresh, actions) } }
        picture()
        // The first one is about running in the background.
        compose.onAllNodesWithText("Allow").onLast().performClick()
        compose.onNodeWithText("Install by itself").performClick()
        assertEquals("it can be refused without allowing it first", listOf("allow installs", "by itself false"), calls)
    }

    @Test
    fun `update settings dark`() {
        val off = updates(allowed = false, offer = null)
        show(dark = true) { SettingsScreen(view(device("Mac")), true, {}, {}, {}, {}) { UpdateSettings(off, actions) } }
        picture()
    }

    @Test
    fun `update settings large text`() {
        RuntimeEnvironment.setFontScale(2f)
        val looked = updates(offer = null, doing = Doing.NotLooked(Trouble.SERVER))
        show { Surface { UpdateSettings(looked, actions) } }
        picture()
    }

    @Test
    fun `an offer is more important than the last update`() {
        show { UpdateCard(updates(wasUpdated = true), actions) }
        compose.onNodeWithText("Clippond was updated", substring = true).assertDoesNotExist()
        compose.onNodeWithText("Update").performClick()
        assertEquals(listOf("install"), calls)
    }

    @Test
    fun `what we refused can't be downloaded from here`() {
        show { UpdateCard(updates(doing = Doing.Failed(Trouble.NOT_OURS)), actions) }
        compose.onNodeWithText("Download").assertDoesNotExist()
        compose.onNodeWithText("Try again").performClick()
        assertEquals(listOf("install"), calls)
    }
}
