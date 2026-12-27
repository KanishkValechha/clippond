package app.clippond.pairing

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PairingLinkTest {
    @Test
    fun `other codes are not links`() {
        assertTrue(isPairingLink("clippond://pair?v=1"))
        assertFalse(isPairingLink("https://example.com/clippond://pair?"))
    }
}
