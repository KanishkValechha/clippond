package app.clippond.keyboard.stickers

import android.app.Application
import android.graphics.BitmapFactory
import android.graphics.Color
import android.net.Uri
import androidx.test.core.app.ApplicationProvider.getApplicationContext
import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

@RunWith(RobolectricTestRunner::class)
class StickerStoreTest {
    @get:Rule val temporary = TemporaryFolder()

    private val context = getApplicationContext<Application>()
    private var time = 1_000_000L
    private val store = newStore()

    private fun newStore() = StickerStore(context, CoroutineScope(Dispatchers.Default)) { time++ }

    private fun add(bytes: ByteArray) = runBlocking { store.add(temporary.newFile().with(bytes)) }

    private fun wait(until: (List<Sticker>) -> Boolean) =
        runBlocking { withTimeout(5000) { store.all.first(until) } }

    private val files get() = context.filesDir.resolve("stickers").list().orEmpty().filter { it.endsWith("webp") || it.endsWith("gif") }

    @Test
    fun `a large picture becomes a small WebP that is still transparent`() {
        assertEquals(Added.YES, add(face(1600, 800).png()))
        val sticker = store.all.value.single()
        assertEquals("image/webp", sticker.mime)
        val saved = BitmapFactory.decodeFile(sticker.file.path)
        assertEquals(512 to 256, saved.width to saved.height)
        assertEquals(0, Color.alpha(saved.getPixel(0, 0)))
        assertEquals(255, Color.alpha(saved.getPixel(256, 128)))
        assertEquals("nothing is left behind", 0, context.cacheDir.list().orEmpty().size)
    }

    @Test
    fun `a GIF stays as it is, whatever its name`() {
        val bytes = gif()
        assertEquals(Added.YES, add(bytes))
        val sticker = store.all.value.single()
        assertEquals("image/gif", sticker.mime)
        assertArrayEquals(bytes, sticker.file.readBytes())
    }

    @Test
    fun `the same picture is there once`() {
        repeat(2) { assertEquals(Added.YES, add(gif())) }
        assertEquals(1, store.all.value.size)
    }

    @Test
    fun `hostile files are turned down`() {
        assertEquals(Added.NO_PICTURE, add(ByteArray(0)))
        assertEquals(Added.NO_PICTURE, add("<svg onload=…>".toByteArray()))
        assertEquals(Added.NO_PICTURE, add("GIF89a".toByteArray()))
        assertEquals(Added.NO_PICTURE, add(face(300, 300).png().copyOf(40)))
        assertEquals("a tiny file that says it is huge", Added.TOO_LARGE, add(gif(60_000, 60_000)))
        assertEquals(Added.TOO_LARGE, add(gif() + ByteArray(11 shl 20)))
        assertEquals(emptyList<Sticker>(), store.all.value)
        assertEquals(emptyList<String>(), files)
    }

    @Test
    fun `an app that never stops sending is stopped`() {
        val endless = object : InputStream() {
            override fun read() = 0
            override fun read(b: ByteArray) = b.size
        }
        assertEquals(Added.TOO_LARGE, runBlocking { store.add { endless } })
        assertEquals(Added.NO_PICTURE, runBlocking { store.add { throw IOException() } })
        val failing = Uri.parse("content://pictures/1")
        shadowOf(context.contentResolver).registerInputStreamSupplier(failing) { throw IllegalStateException() }
        assertEquals(Added.NO_PICTURE, runBlocking { store.add(failing) })
    }

    @Test
    fun `a picture from another app is taken`() {
        val uri = Uri.parse("content://pictures/2")
        shadowOf(context.contentResolver).registerInputStream(uri, ByteArrayInputStream(face(64, 64).png()))
        assertEquals(Added.YES, runBlocking { store.add(uri) })
    }

    @Test
    fun `favourites come first, then the ones used last, also next time`() {
        for (color in listOf(Color.RED, Color.GREEN, Color.BLUE)) add(gif(color = color))
        val (blue, green, red) = store.all.value
        store.used(red)
        wait { it.first().file == red.file }
        store.setFavourite(green, true)
        wait { it.first().file == green.file }
        val order = listOf(green, red, blue).map(Sticker::file)
        assertEquals(order, store.all.value.map(Sticker::file))
        assertEquals(store.all.value, newStore().run { runBlocking { load() }; all.value })
    }

    @Test
    fun `a deleted one can be brought back`() {
        add(gif())
        val sticker = store.all.value.single()
        store.delete(sticker)
        wait { it.isEmpty() }
        assertEquals(emptyList<String>(), files)
        store.bringBack(sticker)
        wait { it == listOf(sticker) }
        assertTrue(sticker.file.exists())
    }

    @Test
    fun `without its index the stickers are still there`() {
        add(gif())
        val folder = context.filesDir.resolve("stickers")
        File(folder, "index").writeText("nonsense\n\t\t\n")
        assertEquals(1, newStore().run { runBlocking { load() }; all.value.size })
    }
}
