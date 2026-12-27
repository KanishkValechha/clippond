package app.clippond.ui

import android.app.Application
import androidx.test.core.app.ApplicationProvider.getApplicationContext
import app.clippond.device
import app.clippond.rust.Delivery
import app.clippond.rust.DeviceState
import app.clippond.rust.NotSent
import app.clippond.rust.Notice
import app.clippond.rust.NoticeKind
import app.clippond.rust.RefusedBecause
import app.clippond.rust.SendOutcome
import app.clippond.rust.Unreachable
import app.clippond.sent
import app.clippond.view
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class WordsTest {
    private val words = Words(getApplicationContext<Application>().resources)

    private fun says(expected: String, said: String) =
        assertEquals(expected, said.filterNot { it in "\u2068\u2069" })

    @Test
    fun `only a connected device counts as connected`() {
        for (state in DeviceState.entries - DeviceState.CONNECTED) {
            says("Mac is not connected", words.summary(view(device("Mac", state))))
            says("Not connected", words.tile(view(device("Mac", state))))
        }
        says("Connected to Mac", words.summary(view(device("Mac"), device("PC", DeviceState.ASLEEP))))
        says("Connected to 2 devices", words.summary(view(device("Mac"), device("PC"))))
        says("Mac is paused", words.summary(view(device("Mac", paused = true))))
        says("Mac is paused", words.tile(view(device("Mac", paused = true))))
        says("Connected to PC", words.summary(view(device("Mac", paused = true), device("PC"))))
        says("Paused. Nothing is sent or received.", words.summary(view(device("Mac"), paused = true)))
        says("Paused", words.tile(view(device("Mac"), paused = true)))
        says("No devices yet", words.summary(view()))
    }

    @Test
    fun `a device that can't be reached says why, or since when`() {
        val now = 10_000_000L
        val then = (now - 5 * 60_000).toULong()
        val gone = device("Mac", DeviceState.NOT_REACHABLE, Unreachable.NO_ANSWER, then)
        says("Last answered 5 minutes ago", words.deviceLine(gone, now))
        says("Not connected yet", words.deviceLine(gone.copy(lastContactMs = null), now))
        says("Clippond isn’t running there", words.deviceLine(gone.copy(why = Unreachable.NOT_RUNNING), now))
        says("macOS · this network · paused there", words.deviceLine(device("Mac", paused = true), now))
    }

    @Test
    fun `a clip is received only once it is on a clipboard`() {
        val mac = device("Mac")
        fun status(vararg to: Pair<app.clippond.rust.Device, Delivery>) =
            words.clipStatus(sent(*to), view(*to.map { it.first }.toTypedArray()))
        says("Received by Mac", status(mac to Delivery.OnClipboard))
        says("Sending to Mac", status(mac to Delivery.Received))
        says("Sending to Mac, 40%", status(mac to Delivery.Sending(40u, 100u)))
        says("Mac is paused", status(mac to Delivery.Refused(RefusedBecause.PAUSED)))
        val away = device("PC", DeviceState.ASLEEP)
        says("Not received yet, waiting for PC", status(away to Delivery.Waiting))
        says("Not received yet, waiting for PC", status(away to Delivery.Received))
        says("Received by Mac · 1 waiting", status(mac to Delivery.OnClipboard, away to Delivery.Waiting))
    }

    @Test
    fun `sending by hand says what became of it`() {
        says("Sent to Mac", words.outcome(SendOutcome.Sent("Mac")))
        says("Not sent: it is marked as private.", words.outcome(SendOutcome.Sensitive))
        says("Mac has something newer", words.outcome(SendOutcome.Refused("Mac", RefusedBecause.NEWER)))
        says("Not sent: it is over 50 MB.", words.outcome(SendOutcome.NotSent(NotSent.TOO_LARGE)))
    }

    @Test
    fun `notices name who did it and how many more there are`() {
        val added = NoticeKind.DeviceAdded("id", "PC", by = "Mac", byId = "other")
        says(
            "Mac added PC. If that wasn’t you, remove Mac here too. 2 more like it.",
            words.notice(Notice(1u, 0u, added, 2u)),
        )
    }

    @Test
    fun `time is told in the largest unit`() {
        val s = 1000L
        says("just now", words.ago(100, 50))
        says("1 minute ago", words.ago(0, 119 * s))
        says("23 hours ago", words.ago(0, 86_399 * s))
        says("2 days ago", words.ago(0, 2 * 86_400 * s))
    }
}
