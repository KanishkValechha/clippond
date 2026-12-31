package app.clippond.keyboard.look

import androidx.core.graphics.ColorUtils

/**
 * A quiet theme in one colour. The lightness of each part is the same for every hue, as the
 * eye sees it, so all of them are equally easy to read.
 */
internal fun tinted(hue: Float, dark: Boolean, strength: Float = 1f): Colors {
    fun of(chroma: Float, lightness: Float) = ColorUtils.M3HCTToColor(hue, chroma * strength, lightness)
    return if (dark) Colors(
        background = of(14f, 11f),
        key = of(18f, 25f),
        other = of(16f, 17f),
        pressed = of(26f, 42f),
        ink = of(5f, 95f),
        quiet = of(14f, 78f),
        accent = of(44f, 80f),
        onAccent = of(24f, 14f),
    ) else Colors(
        background = of(17f, 88f),
        key = of(4f, 98.5f),
        other = of(21f, 79f),
        pressed = of(30f, 69f),
        ink = of(14f, 11f),
        quiet = of(18f, 36f),
        accent = of(50f, 40f),
        onAccent = of(0f, 100f),
    )
}
