package app.clippond

import android.content.Intent
import android.net.Uri
import app.clippond.keyboard.settings.KeyboardPage
import app.clippond.keyboard.settings.keyboardPage
import app.clippond.keyboard.settings.keyboardSettingsIntent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

@RunWith(RobolectricTestRunner::class)
class OpenedTest {
    private val context = RuntimeEnvironment.getApplication()
    private val opened = Opened()

    @Test
    fun `the keyboard opens its settings, at a page if it names one`() {
        opened.take(keyboardSettingsIntent(context, KeyboardPage.CLIPBOARD))
        assertEquals(KeyboardPage.CLIPBOARD, opened.keyboardSettings?.keyboardPage())
        opened.take(keyboardSettingsIntent(context).putExtra("app.clippond.KEYBOARD_PAGE", "NO_SUCH_PAGE"))
        assertNotNull(opened.keyboardSettings)
        assertNull(opened.keyboardSettings?.keyboardPage())
    }

    @Test
    fun `of a link and the settings, the later one counts`() {
        val link = Intent(Intent.ACTION_VIEW, Uri.parse("clippond://pair?made=up"))
        opened.take(keyboardSettingsIntent(context))
        opened.take(link)
        assertEquals(null to true, opened.keyboardSettings to opened.isNew)
        opened.take(keyboardSettingsIntent(context))
        assertNotNull(opened.keyboardSettings)
        assertEquals(false, opened.isNew)
    }

    @Test
    fun `nothing is opened again from the list of recent apps`() {
        val link = Intent(Intent.ACTION_VIEW, Uri.parse("clippond://pair?made=up"))
        for (intent in listOf(keyboardSettingsIntent(context), Intent(link), Intent(Intent.ACTION_MAIN))) {
            opened.take(intent.addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY))
        }
        assertEquals(Triple(null, null, false), Triple(opened.keyboardSettings, opened.link, opened.isNew))
        opened.take(link)
        assertEquals(link.dataString to true, opened.link to opened.isNew)
    }
}
