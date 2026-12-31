package app.clippond.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import app.clippond.update.Doing
import app.clippond.update.card
import app.clippond.update.updates
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w360dp-h740dp-mdpi")
class ChangingTest {
    @get:Rule val compose = createComposeRule()

    @Test
    fun `what is below a card moves up smoothly once it goes, and no gap stays`() {
        var card by mutableStateOf<String?>("news")
        compose.setContent {
            Column {
                Changing(card, { it }) { now -> now?.let { Box(Modifier.height(100.dp)) { Text(it) } } }
                Text("below")
            }
        }
        fun top() = compose.onNodeWithText("below").fetchSemanticsNode().positionInRoot.y
        assertEquals("the card and the gap", 116f, top())
        compose.mainClock.autoAdvance = false
        card = null
        repeat(6) {
            compose.mainClock.advanceTimeByFrame()
            compose.waitForIdle()
        }
        assertTrue("on its way: ${top()}", top() in 1f..115f)
        compose.mainClock.autoAdvance = true
        compose.waitForIdle()
        assertEquals(0f, top())
        compose.onNodeWithText("news").assertDoesNotExist()
    }

    @Test
    fun `a card that is going takes no more taps`() {
        var card by mutableStateOf("offer")
        var taps = 0
        compose.setContent {
            Changing(card, { it }) { now ->
                val button = if (now == "offer") Modifier.clickable { taps++ } else Modifier
                Box(Modifier.fillMaxWidth().height(100.dp).then(button)) { Text(now) }
            }
        }
        fun tap() = compose.onRoot().performTouchInput { click(Offset(100f, 50f)) }
        tap()
        compose.waitForIdle()
        assertEquals(1, taps)
        compose.mainClock.autoAdvance = false
        card = "fetching"
        repeat(3) {
            compose.mainClock.advanceTimeByFrame()
            compose.waitForIdle()
        }
        compose.onNodeWithText("offer").assertExists()
        tap()
        compose.mainClock.autoAdvance = true
        compose.waitForIdle()
        assertEquals(1, taps)
    }

    @Test
    fun `the card stays while an update is fetched`() {
        val fetching = updates(doing = Doing.Fetching(1)).card
        assertEquals(fetching, updates(doing = Doing.Fetching(2)).card)
        assertNotEquals(fetching, updates(doing = Doing.Installing).card)
        assertNotEquals(fetching, updates().card)
    }
}
