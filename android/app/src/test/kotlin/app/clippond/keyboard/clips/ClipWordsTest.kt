package app.clippond.keyboard.clips

import android.app.Application
import androidx.test.core.app.ApplicationProvider.getApplicationContext
import app.clippond.device
import app.clippond.rust.Device
import app.clippond.rust.DeviceState
import app.clippond.sync.SyncState
import app.clippond.view
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class ClipWordsTest {
    private val res = getApplicationContext<Application>().resources
    private val mac = device("Mac")

    private fun line(vararg devices: Device, paused: Boolean = false, sends: Boolean = true) =
        res.syncLine(SyncState.Running(view(*devices, paused = paused)), sends).filter { it !in "\u2068\u2069" }

    @Test
    fun `it promises to send only where a copy would go`() {
        assertEquals("Sends to Mac", line(mac, device("PC", paused = true)))
        assertEquals("Sends to 2 devices", line(mac, device("PC")))
        assertEquals("Mac is not connected", line(device("Mac", DeviceState.ASLEEP)))
        assertEquals("Mac is paused", line(device("Mac", paused = true)))
        assertEquals("Copies aren’t sent by themselves", line(mac, sends = false))
        assertEquals("Paused. Nothing is sent or received.", line(mac, paused = true))
        assertEquals("No devices yet", line())
    }

    @Test
    fun `ages are short`() {
        val minute = 60_000L
        val ages = listOf(0, 5, 119, 60 * 24 * 3 + 5).map { res.shortAge(0, it * minute) }
        assertEquals(listOf("now", "5 min", "1 h", "3 d"), ages)
        assertEquals("now", res.shortAge(minute * 9, 0))
    }

    @Test
    fun `a link is an address and nothing else`() {
        assertTrue(listOf("https://a.b/c", " HTTP://a.b\n", "www.example.com").all(::isLink))
        assertFalse(listOf("https://", "see https://a.b", "https://a.b https://c.d", "readme.md", "").any(::isLink))
    }
}
