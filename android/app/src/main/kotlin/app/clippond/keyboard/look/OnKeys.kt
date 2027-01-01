package app.clippond.keyboard.look

import android.graphics.Color
import androidx.core.graphics.ColorUtils.compositeColors
import androidx.core.graphics.ColorUtils.setAlphaComponent

/**
 * What the keys are painted with, as a theme counts on having borders around its keys and no picture
 * behind them. [dim] is how much of a picture the background hides, in percent, or null without one.
 */
internal fun Colors.onKeys(borders: Boolean, dim: Int?): Colors {
    val colors = if (borders) this else withoutBorders()
    return if (dim == null) colors else colors.overPhoto(borders, dim)
}

/** The letters stand on the background, and only the space bar still has a colour. */
private fun Colors.withoutBorders(): Colors {
    val behind = listOf(background, lower)
    val letters = readable(ink, behind, 7.0)
    fun ends(space: Int) = behind + behind.map { compositeColors(space, it) }
    val hints = readable(quiet, behind, 4.5)
    val space = if (weakest(hints, ends(key)) >= 4.5) key else setAlphaComponent(letters, 0x1A)
    val same = enter == key
    return copy(
        key = space,
        ink = letters,
        quiet = readable(hints, ends(space), 4.5),
        otherInk = readable(otherInk, behind, 4.5),
        enter = if (same) space else enter,
        onEnter = if (same) readable(onEnter, behind, 4.5) else onEnter,
    )
}

/**
 * The picture shows through every key, but no more than what is written there allows. That has to be
 * read as well as without a picture, or at least well enough, whatever the picture is.
 */
private fun Colors.overPhoto(borders: Boolean, dim: Int): Colors {
    // The end of the background where letters are easier to read.
    val behind = listOf(background, lower).maxBy { contrast(ink, compositeColors(key, it)) }
    fun solid(key: Int) = compositeColors(key, behind)
    fun least(ink: Int, key: Int, enough: Double) = minOf(enough, contrast(ink, solid(key)))
    // Without borders, only enter is left to look like a key.
    if (!borders) {
        val clear = Color.TRANSPARENT
        val enters = solid(enter)
        return copy(key = clear, other = clear, enter = enters, onEnter = readable(onEnter, enters, least(onEnter, enter, 4.5)))
    }
    val cover = setAlphaComponent(background, dim * 255 / 100)
    val pictures = listOf(WHITE, BLACK).map { compositeColors(cover, it) }
    fun on(glass: Int) = pictures.map { compositeColors(glass, it) }
    fun hints(glass: Int) = readable(quiet, on(glass), least(quiet, key, 4.5))
    val written = listOf(Written(key, ink, 7.0), Written(other, otherInk, 4.5), Written(enter, onEnter, 4.5))

    // Keys that look the same without a picture do so with one.
    fun glass(of: Int) = (CLEAREST..255 step 15).map { setAlphaComponent(solid(of), it) }.firstOrNull { glass ->
        written.filter { it.key == of }.all { weakest(it.ink, on(glass)) >= least(it.ink, of, it.enough) } &&
            (of != key || weakest(hints(glass), on(glass)) >= least(quiet, key, 4.5))
    } ?: solid(of)

    val keys = glass(key)
    return copy(
        key = keys,
        quiet = hints(keys),
        other = glass(other),
        enter = if (enter == key) keys else solid(enter),
    )
}

private class Written(val key: Int, val ink: Int, val enough: Double)

/** Of 255. */
private const val CLEAREST = 150
