package app.clippond.keyboard.settings

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import java.io.File
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

@RunWith(RobolectricTestRunner::class)
class KeyboardPhotoTest {
    private val context = RuntimeEnvironment.getApplication()
    private val photo = KeyboardPhoto(context)

    private fun picture(width: Int, height: Int): Uri {
        val file = File(context.cacheDir, "picture")
        file.outputStream().use {
            Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.PNG, 100, it)
        }
        return Uri.fromFile(file)
    }

    private fun size() = BitmapFactory.decodeFile(photo.file.path).run { width to height }

    @Test
    fun `makes a large picture smaller and leaves a small one`() = runTest {
        assertTrue(photo.take(picture(3200, 800)))
        assertEquals(1600 to 400, size())
        assertTrue(photo.take(picture(300, 200)))
        assertEquals(300 to 200, size())
        photo.remove()
        assertFalse(photo.file.exists())
    }

    @Test
    fun `keeps the old one if the new one is no picture`() = runTest {
        photo.take(picture(300, 200))
        val before = photo.file.readBytes()
        val broken = File(context.cacheDir, "broken").apply { writeText("no picture") }
        assertFalse(photo.take(Uri.fromFile(broken)))
        assertFalse(photo.take(Uri.fromFile(File(context.cacheDir, "gone"))))
        assertArrayEquals(before, photo.file.readBytes())
        val files = photo.file.parentFile!!.list()!!.filter { it.startsWith("keyboard-photo") }
        assertEquals("nothing half done stays", listOf(photo.file.name), files)
    }
}
