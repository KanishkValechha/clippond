package app.clippond.update

import app.clippond.rust.UpdateOffer
import app.clippond.rust.UpdateState
import org.junit.Assert.assertEquals
import org.junit.Test

val offer = UpdateOffer("0.1.3", "Pictures arrive faster.", "https://example.com/", "https://example.com/apk", 3u, byHand = false)

fun updates(
    allowed: Boolean = true,
    byItself: Boolean = false,
    offer: UpdateOffer? = app.clippond.update.offer,
    mayInstall: Boolean = true,
    doing: Doing = Doing.Nothing,
    wasUpdated: Boolean = false,
) = UpdateView(UpdateState(allowed, byItself, checkedMs = null, offer), mayInstall, doing, wasUpdated)

class PlanTest {
    private fun plan(view: UpdateView, isHere: Boolean = false, gaveUp: Boolean = false) =
        Plan.of(view, isHere, gaveUp)

    @Test
    fun `without a new version there is nothing to do`() {
        assertEquals(Plan(fetch = false, install = false, tell = false), plan(updates(offer = null, byItself = true)))
    }

    @Test
    fun `it is fetched and installed only for those who want that`() {
        assertEquals(Plan(fetch = false, install = false, tell = true), plan(updates()))
        assertEquals(Plan(fetch = false, install = false, tell = true), plan(updates(), isHere = true))
        val byItself = updates(byItself = true)
        assertEquals(Plan(fetch = true, install = false, tell = false), plan(byItself))
        assertEquals(Plan(fetch = false, install = true, tell = false), plan(byItself, isHere = true))
    }

    @Test
    fun `what was skipped before waits for a tap`() {
        val skipped = updates(byItself = true, offer = offer.copy(byHand = true))
        assertEquals(Plan(fetch = false, install = false, tell = false), plan(skipped))
        assertEquals(Plan(fetch = false, install = false, tell = false), plan(skipped, isHere = true))
    }

    @Test
    fun `if it can't come by itself, the user hears of it`() {
        val notAllowed = updates(byItself = true, mayInstall = false)
        assertEquals(Plan(fetch = false, install = false, tell = true), plan(notAllowed, isHere = true))
        val nothing = Plan(fetch = false, install = false, tell = false)
        assertEquals("nobody may look any more", nothing, plan(updates(allowed = false, byItself = true)))
        val failed = plan(updates(byItself = true), isHere = true, gaveUp = true)
        assertEquals(Plan(fetch = false, install = false, tell = true), failed)
        assertEquals("not again and again", false, plan(updates(byItself = true), gaveUp = true).fetch)
    }
}
