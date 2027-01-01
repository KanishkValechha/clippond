package app.clippond.keyboard.themes

import android.graphics.Color
import androidx.core.graphics.ColorUtils
import androidx.core.graphics.ColorUtils.compositeColors
import app.clippond.keyboard.look.BLACK
import app.clippond.keyboard.look.Colors
import app.clippond.keyboard.look.WHITE
import app.clippond.keyboard.look.colorsFor
import app.clippond.keyboard.look.contrast
import app.clippond.keyboard.look.onKeys
import app.clippond.keyboard.look.readable
import app.clippond.keyboard.look.recoloured
import app.clippond.keyboard.look.surprise
import app.clippond.keyboard.settings.Accent
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.settings.Theme
import kotlin.random.Random
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

/** Nobody can be left with a keyboard that they can't read. */
@RunWith(RobolectricTestRunner::class)
class ColoursTest {
    private val context = RuntimeEnvironment.getApplication()
    private val dark = colorsFor(context, KeyboardSettings(theme = Theme.DARK))

    private fun check(name: String, colors: Colors) {
        for (behind in listOf(colors.background, colors.lower)) {
            fun check(what: String, ink: Int, key: Int, least: Double) {
                val found = contrast(ink, compositeColors(key, behind))
                assertTrue("$name: $what has $found", found >= least)
            }
            check("a letter", colors.ink, colors.key, 7.0)
            check("a hint", colors.quiet, colors.key, 4.5)
            check("a sign", colors.otherInk, colors.other, 4.5)
            check("enter", colors.onEnter, colors.enter, 4.5)
        }
        val panel = colors.onBackground()
        assertTrue("$name: highlight", contrast(panel.onAccent, panel.accent) >= 4.5)
        assertTrue("$name: panel", contrast(panel.ink, panel.background) >= 4.5 && contrast(panel.ink, panel.key) >= 4.5)
        assertTrue("$name: chip", contrast(panel.ink, panel.other) >= 4.5)
    }

    @Test
    fun `every theme can be read, by day and by night`() = Theme.entries.forEach {
        for (night in listOf(false, true)) check("$it $night", colorsFor(context, KeyboardSettings(theme = it), night))
    }

    private fun themes() = Theme.entries.flatMap { theme ->
        listOf(false, true).map { "$theme $it" to colorsFor(context, KeyboardSettings(theme = theme), it) }
    }

    @Test
    fun `a press is easy to see on every key`() = themes().forEach { (name, colors) ->
        fun lab(colour: Int) = DoubleArray(3).also { ColorUtils.colorToLAB(colour, it) }
        for (key in listOf(colors.key, colors.other)) {
            val found = ColorUtils.distanceEuclidean(lab(colors.pressed), lab(compositeColors(key, colors.background)))
            assertTrue("$name has $found", found > 8)
        }
    }

    @Test
    fun `a copy of a theme has nothing to fix`() = themes().forEach { (name, colors) ->
        assertEquals(name, colors, colors.readable(letters = 4.5, rest = 3.0))
    }

    /** With dark keys on a light background, the letters are as light as that. */
    @Test
    fun `letters without borders can be read on the background`() = themes().forEach { (name, theme) ->
        val colors = theme.onKeys(borders = false, dim = null)
        for (behind in listOf(theme.background, theme.lower)) {
            assertTrue("$name: letter", contrast(colors.ink, behind) >= 7)
            assertTrue("$name: hint", contrast(colors.quiet, behind) >= 4.5)
            assertTrue("$name: sign", contrast(colors.otherInk, behind) >= 4.5)
            assertTrue("$name: space", contrast(colors.quiet, compositeColors(colors.key, behind)) >= 4.5)
            if (colors.enter == colors.key) assertTrue("$name: enter", contrast(colors.onEnter, behind) >= 4.5)
        }
    }

    /** At any place of the slider that dims it. */
    @Test
    fun `everything can be read over a white picture as well as over a black one`() = themes().forEach { (name, theme) ->
        for (dim in 0..90 step 30) {
            val colors = theme.onKeys(borders = true, dim = dim)
            val cover = ColorUtils.setAlphaComponent(theme.background, dim * 255 / 100)
            for (picture in listOf(WHITE, BLACK)) {
                fun check(what: String, ink: Int, key: Int, least: Double) {
                    val found = contrast(ink, compositeColors(key, compositeColors(cover, picture)))
                    assertTrue("$name, $dim%: $what has $found", found >= least)
                }
                check("a letter", colors.ink, colors.key, 7.0)
                check("a hint", colors.quiet, colors.key, 4.5)
                check("a sign", colors.otherInk, colors.other, 4.5)
                check("enter", colors.onEnter, colors.enter, 4.5)
            }
            val before = listOf(theme.ink, theme.otherInk, theme.onEnter)
            assertEquals("$name, $dim%: colours stay", before, listOf(colors.ink, colors.otherInk, colors.onEnter))
            assertEquals("$name, $dim%: enter", theme.enter == theme.key, colors.enter == colors.key)
        }
    }

    /** Somebody may want weak letters. A picture must not make them any weaker, nor change their colour. */
    @Test
    fun `a picture leaves an own theme as it is`() {
        val random = Random(3)
        fun any() = random.nextInt() or (0xFF shl 24)
        repeat(500) {
            val own = Colors(any(), any(), any(), any(), any(), any(), any(), any())
            val dim = random.nextInt(0, 91)
            val colors = own.onKeys(borders = true, dim = dim)
            assertEquals(listOf(own.ink, own.otherInk, own.onEnter), listOf(colors.ink, colors.otherInk, colors.onEnter))
            val cover = ColorUtils.setAlphaComponent(own.background, dim * 255 / 100)
            for (picture in listOf(WHITE, BLACK)) {
                val key = compositeColors(colors.key, compositeColors(cover, picture))
                assertTrue("letter", contrast(own.ink, key) >= minOf(7.0, contrast(own.ink, own.key)))
                assertTrue("hint", contrast(colors.quiet, key) >= minOf(4.5, contrast(own.quiet, own.key)))
            }
        }
    }

    @Test
    fun `without borders, enter stays a key over a picture`() = themes().forEach { (name, theme) ->
        val colors = theme.onKeys(borders = false, dim = 40)
        assertEquals(name, 255, Color.alpha(colors.enter))
        assertTrue(name, contrast(colors.onEnter, colors.enter) >= 4.5)
    }

    @Test
    fun `what was fixed needs no second fix`() {
        val random = Random(2)
        fun any() = random.nextInt() or (0xFF shl 24)
        repeat(2000) {
            val wild = Colors(any(), random.nextInt(), random.nextInt(), any(), any(), any(), any(), any(), lower = any(), enter = random.nextInt())
            val fixed = wild.readable()
            assertEquals(fixed, fixed.readable(letters = 4.5, rest = 3.0))
        }
    }

    @Test
    fun `so can one made from a colour, and every surprise`() {
        for (accent in Accent.entries) for (night in listOf(true, false)) check("$accent $night", dark.recoloured(accent, night))
        val random = Random(1)
        repeat(300) { check("surprise $it", dark.surprise(random)) }
    }

    @Test
    fun `changes a colour only as far as needed`() {
        val grey = 0xFF808080.toInt()
        assertEquals(grey, readable(grey, on = 0xFF000000.toInt(), least = 4.5))
        assertEquals(4.5, contrast(readable(grey, on = 0xFF606060.toInt(), least = 4.5), 0xFF606060.toInt()), 0.6)
    }

    /** Somebody may put light letters on dark keys on a light background. */
    @Test
    fun `what stands on the background can be read there, whatever the letters are`() {
        val panel = colorsFor(context, KeyboardSettings(theme = Theme.TYPEWRITER)).onBackground()
        assertTrue(contrast(panel.ink, panel.background) >= 4.5)
        assertTrue(contrast(panel.icons, panel.background) >= 3)
    }
}
