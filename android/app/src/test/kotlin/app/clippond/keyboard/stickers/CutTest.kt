package app.clippond.keyboard.stickers

import android.graphics.Color
import androidx.compose.ui.geometry.Offset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class CutTest {
    private val middle = Offset(0.5f, 0.5f)
    private fun plain(width: Int, height: Int) = Cut(face(width, height).apply { eraseColor(Color.RED) })

    @Test
    fun `left alone, the whole picture is kept`() {
        val made = plain(400, 200).make()!!
        assertEquals(512, made.width)
        // The edges may be soft, which is a pixel more on either side.
        assertTrue("${made.height}", made.height in 256..258)
        assertEquals(Color.RED, made.getPixel(5, 5))
    }

    @Test
    fun `round has empty corners`() {
        val made = plain(300, 300).apply { shape = CutShape.ROUND }.make()!!
        assertEquals(0, Color.alpha(made.getPixel(0, 0)))
        assertEquals(Color.RED, made.getPixel(256, 256))
    }

    @Test
    fun `only what is inside the outline stays`() {
        val cut = plain(400, 400).apply {
            shape = CutShape.OUTLINE
            outline = listOf(Offset(100f, 100f), Offset(300f, 100f), Offset(300f, 300f), Offset(100f, 300f))
        }
        val made = cut.make()!!
        assertTrue("${made.width}", made.width in 200..256)
        assertEquals(Color.RED, made.getPixel(made.width / 2, made.height / 2))
    }

    @Test
    fun `an outline beside the picture leaves nothing`() {
        val cut = plain(400, 100).apply {
            shape = CutShape.OUTLINE
            outline = listOf(Offset(0f, 200f), Offset(50f, 200f), Offset(50f, 240f))
        }
        assertNull(cut.make())
    }

    @Test
    fun `zooming keeps what is under the fingers there`() {
        val cut = plain(400, 400)
        val fingers = Offset(0.3f, 0.4f)
        val before = cut.inPicture(fingers)
        cut.move(Offset.Zero, 2f, fingers)
        val after = cut.inPicture(fingers)
        assertEquals(before.x, after.x, 0.1f)
        assertEquals(before.y, after.y, 0.1f)
    }

    @Test
    fun `the picture can't be lost`() {
        val cut = plain(400, 200)
        cut.move(Offset(50f, -50f), 1f, middle)
        cut.make()!!
        cut.move(Offset.Zero, 1000f, middle)
        assertEquals(Cut.MOST_ZOOM, cut.zoom)
        cut.move(Offset.Zero, 0f, middle)
        assertEquals(1f, cut.zoom)
    }

    @Test
    fun `the text is on it`() {
        val made = plain(300, 300).apply { text = "HELLO" }.make()!!
        val row = 512 - 60
        val colors = (0 until 512).map { made.getPixel(it, row) }.toSet()
        assertTrue(Color.WHITE in colors && Color.BLACK in colors)
    }

    @Test
    fun `two lines of text are close to each other and break no word`() {
        val made = plain(512, 512).apply { text = "Good morning everybody" }.make()!!
        val written = (0 until 512).filter { y -> (0 until 512).any { made.getPixel(it, y) == Color.WHITE } }
        val gaps = written.zipWithNext { a, b -> b - a }.max()
        assertTrue("$gaps", gaps < 30)
        val long = plain(512, 512).apply { text = "Congratulations" }.make()!!
        val lines = (0 until 512).filter { y -> (0 until 512).any { long.getPixel(it, y) == Color.WHITE } }
        assertTrue("${lines.size}", lines.last() - lines.first() < 80)
    }
}
