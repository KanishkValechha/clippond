package app.clippond.keyboard.bar

import android.app.Application
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.net.Uri
import android.os.PersistableBundle
import android.os.SystemClock
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import androidx.test.core.app.ApplicationProvider.getApplicationContext
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

/** Uses Robolectric's pretend clipboard. */
@RunWith(RobolectricTestRunner::class)
class JustCopiedTest {
    private val context = getApplicationContext<Application>()
    private val manager = context.getSystemService(ClipboardManager::class.java)
    private var removedUntil = 0L
    private val copied = JustCopied(context) { removedUntil }
    private val field = BaseInputConnection(View(context), true)

    @Before
    fun start() {
        SystemClock.setCurrentTimeMillis(System.currentTimeMillis())
    }

    private fun copy(text: String, sensitive: Boolean = false) =
        manager.setPrimaryClip(ClipData.newPlainText("", text).apply {
            description.extras = PersistableBundle().apply { putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, sensitive) }
        })

    private fun paste() = runBlocking { copied.paste(field, EditorInfo()) }

    @Test
    fun `what was copied is offered until it is pasted`() {
        copy(" two\n words ")
        assertEquals("two words", copied.look())
        assertEquals(Pasted.DONE, paste())
        assertEquals(" two\n words ", field.editable.toString())
        assertNull(copied.look())
    }

    @Test
    fun `nothing sensitive shows, and a tap pastes what was shown`() {
        copy("shown")
        copied.look()
        copy("a made-up password", sensitive = true)
        assertEquals(Pasted.DONE, paste())
        assertEquals("shown", field.editable.toString())
        assertNull(copied.look())
        assertEquals(Pasted.FAILED, paste())
    }

    @Test
    fun `nothing is kept once the keyboard is gone`() {
        copy("shown")
        copied.look()
        copied.forget()
        assertEquals(Pasted.FAILED, paste())
    }

    @Test
    fun `what was deleted from the history isn't offered either`() {
        copy("one")
        removedUntil = manager.primaryClipDescription!!.timestamp - 1
        assertEquals("one", copied.look())
        removedUntil++
        assertNull(copied.look())
    }

    @Test
    fun `a picture that can't be read any more is said, and nothing breaks`() {
        val uri = Uri.parse("content://pictures/gone")
        shadowOf(context.contentResolver).registerInputStreamSupplier(uri) { throw SecurityException("no longer yours") }
        manager.setPrimaryClip(ClipData("", arrayOf("image/png"), ClipData.Item(uri)))
        assertEquals("Image", copied.look())
        assertEquals(Pasted.FAILED, paste())
    }
}
