package app.clippond.ui

import android.animation.ValueAnimator
import androidx.activity.BackEventCompat
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedDispatcher
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Text
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.LayoutDirection
import androidx.navigation3.runtime.NavKey
import androidx.navigation3.runtime.entryProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.util.ReflectionHelpers.ClassParameter.from
import org.robolectric.util.ReflectionHelpers.callStaticMethod

private data class Named(val name: String) : NavKey

/** How one page gives way to another. The screen is 400 wide. */
@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w400dp-h740dp-mdpi")
class PagesTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private val stack = mutableStateListOf<NavKey>(Named("home"))
    private val taps = mutableListOf<String>()
    private var news by mutableIntStateOf(0)

    private fun show(direction: LayoutDirection = LayoutDirection.Ltr) {
        compose.setContent {
            val text = "news $news"
            val page = entryProvider<NavKey> {
                entry<Named> { (name) ->
                    Box(Modifier.fillMaxSize().testTag(name).clickable { taps += name }) { Text(text) }
                }
            }
            CompositionLocalProvider(LocalLayoutDirection provides direction) {
                Pages(stack, onBack = { stack.removeAt(stack.lastIndex) }, page)
            }
        }
        compose.mainClock.autoAdvance = false
    }

    private fun go(to: String) = compose.runOnIdle { stack.add(Named(to)) }
    private fun back() = compose.runOnIdle { stack.removeAt(stack.lastIndex) }

    /** Frame by frame, as where a page is depends on the layout of each. */
    private fun later(ms: Long) = repeat((ms / 16).toInt()) {
        compose.mainClock.advanceTimeByFrame()
        compose.waitForIdle()
    }
    private fun left(page: String) = compose.onNodeWithTag(page).fetchSemanticsNode().positionInRoot.x
    private fun isGone(page: String) = compose.onNodeWithTag(page).assertDoesNotExist()

    private fun finger(what: (OnBackPressedDispatcher) -> Unit) {
        compose.runOnUiThread { what(compose.activity.onBackPressedDispatcher) }
        later(50)
    }
    private fun at(progress: Float) = BackEventCompat(progress * 400, 300f, progress, BackEventCompat.EDGE_LEFT)

    @Test
    fun `a page slides in over the one before and out the same way`() {
        show()
        go("settings")
        later(150)
        assertTrue("it is on its way: ${left("settings")}", left("settings") in 50f..350f)
        assertTrue("the one below moves less: ${left("home")}", left("home") in -100f..-20f)
        later(500)
        assertEquals(0f, left("settings"))
        isGone("home")
        back()
        later(150)
        assertTrue("it goes where it came from: ${left("settings")}", left("settings") in 50f..350f)
        assertTrue(left("home") in -100f..-20f)
        later(500)
        assertEquals(0f, left("home"))
        isGone("settings")
    }

    @Test
    fun `it comes from the left where one reads from the right`() {
        show(LayoutDirection.Rtl)
        go("settings")
        later(150)
        assertTrue("${left("settings")}", left("settings") in -350f..-50f)
        assertTrue("${left("home")}", left("home") in 20f..100f)
    }

    @Test
    fun `news of the engine don't disturb a movement`() {
        show()
        go("settings")
        later(500)
        back()
        later(100)
        val before = left("settings")
        repeat(5) {
            compose.runOnUiThread { news++ }
            later(16)
        }
        assertTrue("from $before it goes on to ${left("settings")}", left("settings") > before + 100)
        later(200)
        isGone("settings")
        assertEquals(0f, left("home"))
    }

    @Test
    fun `a tap counts only once the page stands still`() {
        show()
        go("settings")
        later(100)
        compose.onRoot().performTouchInput { click(center) }
        later(100)
        compose.onRoot().performTouchInput { click(center) }
        later(500)
        assertEquals(emptyList<String>(), taps)
        compose.onRoot().performTouchInput { click(center) }
        later(100)
        assertEquals(listOf("settings"), taps)
    }

    @Test
    fun `back in the middle of a movement turns it around`() {
        show()
        go("settings")
        later(200)
        val before = left("settings")
        back()
        later(64)
        assertTrue("from $before it goes where it came from: ${left("settings")}", left("settings") in before + 1..399f)
        later(1000)
        assertEquals(0f, left("home"))
        isGone("settings")
    }

    @Test
    fun `a page that replaces others comes in as a new one, even if it was among them`() {
        show()
        listOf("settings", "keyboard", "languages").forEach { go(it); later(500) }
        compose.runOnIdle {
            stack.removeAll { it != Named("home") }
            stack.add(Named("keyboard"))
        }
        later(100)
        assertTrue("it slides in: ${left("keyboard")}", left("keyboard") in 50f..399f)
        assertTrue("${left("languages")}", left("languages") in -100f..0f)
    }

    @Test
    fun `the page follows the finger and leaves once it lets go`() {
        show()
        go("settings")
        later(500)
        finger { it.dispatchOnBackStarted(at(0f)) }
        finger { it.dispatchOnBackProgressed(at(0.25f)) }
        assertEquals(100f, left("settings"), 2f)
        assertEquals(-75f, left("home"), 2f)
        finger { it.dispatchOnBackProgressed(at(0.5f)) }
        assertEquals(200f, left("settings"), 2f)
        finger { it.onBackPressed() }
        later(80)
        assertTrue("it goes on from there: ${left("settings")}", left("settings") in 200f..399f)
        later(300)
        isGone("settings")
        assertEquals(listOf<NavKey>(Named("home")), stack.toList())
    }

    @Test
    fun `the finger can take a page that is still on its way`() {
        show()
        go("settings")
        later(100)
        finger { it.dispatchOnBackStarted(at(0f)) }
        finger { it.dispatchOnBackProgressed(at(0.5f)) }
        later(300)
        assertTrue("it goes where it came from: ${left("settings")}", left("settings") > 100)
        assertTrue("${left("home")}", left("home") in -99f..0f)
        val before = left("settings")
        finger { it.dispatchOnBackProgressed(at(0.8f)) }
        assertTrue("from $before it follows to ${left("settings")}", left("settings") > before + 50)
        finger { it.onBackPressed() }
        later(400)
        assertEquals(0f, left("home"))
        isGone("settings")
    }

    @Test
    fun `the page comes back if the finger does`() {
        show()
        go("settings")
        later(500)
        finger { it.dispatchOnBackStarted(at(0f)) }
        finger { it.dispatchOnBackProgressed(at(0.4f)) }
        finger { it.dispatchOnBackCancelled() }
        later(500)
        assertEquals(0f, left("settings"))
        isGone("home")
        assertEquals(2, stack.size)
        compose.onRoot().performTouchInput { click(center) }
        later(100)
        assertEquals(listOf("settings"), taps)
    }

    @Test
    fun `nothing slides if Android's animations are off`() {
        fun speed(scale: Float) =
            callStaticMethod<Unit>(ValueAnimator::class.java, "setDurationScale", from(Float::class.java, scale))
        show()
        go("settings")
        later(500)
        speed(0f)
        try {
            finger { it.dispatchOnBackStarted(at(0f)) }
            finger { it.dispatchOnBackProgressed(at(0.5f)) }
            assertEquals("not even under the finger", 0f, left("settings"))
            finger { it.onBackPressed() }
            later(50)
            assertEquals(0f, left("home"))
            isGone("settings")
        } finally {
            speed(1f)
        }
    }
}
