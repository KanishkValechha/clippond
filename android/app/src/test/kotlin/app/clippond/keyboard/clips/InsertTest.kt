package app.clippond.keyboard.clips

import android.app.Application
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.os.Bundle
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputContentInfo
import androidx.core.content.FileProvider
import androidx.core.view.inputmethod.EditorInfoCompat
import androidx.test.core.app.ApplicationProvider.getApplicationContext
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class InsertTest {
    private val context = getApplicationContext<Application>()

    /** It remembers the folders of the last test. */
    @Before
    fun forgetFolders() {
        val known = FileProvider::class.java.getDeclaredField("sCache").apply { isAccessible = true }
        (known.get(null) as MutableMap<*, *>).clear()
    }

    private inner class Field(vararg types: String) : BaseInputConnection(View(context), true) {
        val info = EditorInfo().also { EditorInfoCompat.setContentMimeTypes(it, arrayOf(*types)) }
        var taken: InputContentInfo? = null

        override fun commitContent(content: InputContentInfo, flags: Int, opts: Bundle?): Boolean {
            taken = content
            return true
        }

        fun type() = taken!!.description.getMimeType(0)
        fun bitmap() = context.contentResolver.openInputStream(taken!!.contentUri)!!.use(BitmapFactory::decodeStream)!!
    }

    private fun insert(field: Field, format: Bitmap.CompressFormat, mime: String) =
        runBlocking { insertPicture(context, field, field.info, picture(format = format, painted = 0.5f), mime) }

    @Test
    fun `a picture goes in as it is if the field takes it`() {
        val field = Field("image/*")
        assertTrue(insert(field, Bitmap.CompressFormat.WEBP_LOSSY, "image/webp"))
        assertEquals("image/webp", field.type())
        assertEquals(80, field.bitmap().width)
    }

    @Test
    fun `or as something it takes`() {
        val field = Field("image/gif", "image/jpeg")
        assertTrue(insert(field, Bitmap.CompressFormat.PNG, "image/png"))
        assertEquals("image/jpeg", field.type())
        // The right half was transparent.
        assertTrue(Color.red(field.bitmap().getPixel(75, 30)) > 250)
    }

    @Test
    fun `a field for text only takes none`() {
        assertFalse(insert(Field(), Bitmap.CompressFormat.PNG, "image/png"))
        assertNull(typeFor("image/png", listOf("video/*", "image/gif")))
    }

    @Test
    fun `a long text goes in whole`() {
        val field = Field()
        val text = "a😀".repeat(30_000)
        assertTrue(runBlocking { insertText(field, text) })
        assertEquals(text, field.editable.toString())
    }

    @Test
    fun `no character is cut in two`() {
        assertEquals(listOf("a", "😀", "b"), parts("a😀b", 2).toList())
        assertEquals(emptyList<String>(), parts("").toList())
    }

    @Test
    fun `a huge picture gets smaller when it has to change`() {
        val field = Field("image/jpeg")
        val huge = picture(width = 6000, height = 4000)
        assertTrue(runBlocking { insertPicture(context, field, field.info, huge, "image/png") })
        assertEquals(3000, field.bitmap().width)
    }
}
