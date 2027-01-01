package app.clippond.keyboard.look

import android.graphics.Color
import androidx.annotation.ColorInt
import androidx.core.graphics.ColorUtils

internal const val WHITE = Color.WHITE
internal const val BLACK = Color.BLACK

/** From 1, where nothing can be seen, to 21. `on` can't be see-through. */
fun contrast(@ColorInt colour: Int, @ColorInt on: Int) = ColorUtils.calculateContrast(colour, on)

/** This colour, or as little lighter or darker as it takes to be read there. */
@ColorInt
fun readable(@ColorInt colour: Int, @ColorInt on: Int, least: Double) = readable(colour, listOf(on), least)

/** The same for something that lies on all of these. If nothing can be read on each, it is the best there is. */
@ColorInt
fun readable(@ColorInt colour: Int, on: List<Int>, least: Double): Int {
    if (weakest(colour, on) >= least) return colour
    val ends = listOf(WHITE, BLACK).sortedByDescending { weakest(it, on) }
    val others = (1..STEPS).flatMap { step -> ends.map { mix(colour, it, step / STEPS.toFloat()) } }
    return others.firstOrNull { weakest(it, on) >= least } ?: others.maxBy { weakest(it, on) }
}

/** The contrast where it is lowest. */
fun weakest(@ColorInt colour: Int, on: List<Int>) = on.minOf { contrast(colour, it) }

/** Some of the second in the first, both solid. Android's own way can round to slightly see-through. */
@ColorInt
fun mix(@ColorInt colour: Int, @ColorInt other: Int, part: Float) =
    ColorUtils.setAlphaComponent(ColorUtils.blendARGB(colour, other, part), 255)

/** Whichever is easier to read there. */
@ColorInt
fun blackOrWhite(@ColorInt on: Int) = if (contrast(WHITE, on) > contrast(BLACK, on)) WHITE else BLACK

private const val STEPS = 25
