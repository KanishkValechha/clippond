package app.clippond.clipboard

import android.app.Application
import android.content.ClipData
import android.content.ClipDescription
import android.net.Uri
import android.os.PersistableBundle
import androidx.test.core.app.ApplicationProvider.getApplicationContext
import java.io.ByteArrayInputStream
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

@RunWith(RobolectricTestRunner::class)
class CopiedTest {
    private val context = getApplicationContext<Application>()

    private fun ClipData.with(edit: PersistableBundle.() -> Unit) =
        apply { description.extras = PersistableBundle().apply(edit) }

    @Test
    fun `text comes with its formatting`() {
        val copied = ClipData.newHtmlText("", "plain", "<b>plain</b>").toCopied(context)!!
        assertEquals("plain" to "<b>plain</b>", copied.text to copied.html)
    }

    @Test
    fun `nothing of a private clip is read`() {
        val clip = ClipData.newPlainText("", "a made-up password")
            .with { putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true) }
        val copied = clip.toCopied(context)!!
        assertTrue(copied.sensitive)
        assertNull(copied.text)
    }

    @Test
    fun `our own clip is known again`() {
        val clip = ClipData.newPlainText("", "from the Mac").with { putString(PhoneClipboard.EXTRA_ID, "abc") }
        assertEquals("abc", clip.toCopied(context)!!.marker)
    }

    @Test
    fun `a PNG is passed on unchanged`() {
        val bytes = byteArrayOf(0x89.toByte(), 'P'.code.toByte(), 'N'.code.toByte(), 'G'.code.toByte(), 1, 2, 3)
        val uri = Uri.parse("content://pictures/1")
        shadowOf(context.contentResolver).registerInputStream(uri, ByteArrayInputStream(bytes))
        val clip = ClipData("", arrayOf("image/png"), ClipData.Item(uri))
        assertTrue(bytes.contentEquals(File(clip.toCopied(context)!!.readyToSend(context).image!!).readBytes()))
    }

    @Test
    fun `what can't be sent is not mistaken for nothing`() {
        val file = ClipData("", arrayOf("application/pdf"), ClipData.Item(Uri.parse("content://files/1")))
        assertTrue(file.toCopied(context)!!.other)
        assertNull(ClipData.newPlainText("", "").toCopied(context))
    }

    @Test
    fun `a broken picture is no picture, and leaves nothing behind`() {
        val folder = context.cacheDir.resolve("sending")
        folder.listFiles().orEmpty().forEach(File::delete)
        val uri = Uri.parse("content://pictures/2")
        shadowOf(context.contentResolver).registerInputStream(uri, ByteArrayInputStream(ByteArray(0)))
        val clip = ClipData("", arrayOf("image/jpeg"), ClipData.Item(uri))
        assertTrue(clip.toCopied(context)!!.readyToSend(context).other)
        assertEquals(0, folder.list()!!.size)
    }
}
