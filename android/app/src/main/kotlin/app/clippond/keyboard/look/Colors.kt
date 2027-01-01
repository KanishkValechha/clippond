package app.clippond.keyboard.look

import androidx.annotation.ColorInt
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color
import androidx.core.graphics.ColorUtils.compositeColors
import kotlinx.serialization.Serializable

/**
 * What the keyboard is painted with. The keys use these as they are. The bar and the
 * panels use what [onBackground] makes of them, as people can choose any colours.
 */
@Immutable
@Serializable
data class Colors(
    @param:ColorInt val background: Int,
    /** Can be see-through, as can [other] and [enter]. */
    @param:ColorInt val key: Int,
    /** Shift, delete and the like. */
    @param:ColorInt val other: Int,
    @param:ColorInt val pressed: Int,
    @param:ColorInt val ink: Int,
    /** Hints in the corner of a key, and text that matters less. */
    @param:ColorInt val quiet: Int,
    @param:ColorInt val accent: Int,
    @param:ColorInt val onAccent: Int,
    /** What the background fades into on its way down. */
    @param:ColorInt val lower: Int = background,
    @param:ColorInt val otherInk: Int = ink,
    @param:ColorInt val enter: Int = accent,
    @param:ColorInt val onEnter: Int = onAccent,
    /** The tools in the bar. */
    @param:ColorInt val icons: Int = quiet,
    @param:ColorInt val outline: Int = quiet,
    val style: KeyStyle = KeyStyle(),
) {
    val dark get() = contrast(WHITE, background) > contrast(BLACK, background)

    /** What lies over the keys, such as a menu. If they are hardly lighter than the background, it is. */
    @get:ColorInt
    val over: Int get() {
        val solid = compositeColors(key, background)
        return if (solid != background && contrast(solid, background) < 1.2) mix(solid, ink, 0.08f) else solid
    }

    /** For what stands on the background and not on a key. All of it can be read there. */
    fun onBackground(): Colors {
        val text = if (contrast(ink, background) >= 4.5) ink else readable(ink, background, 7.0)
        val fill = if (text == ink) compositeColors(key, background) else mix(background, text, 0.1f)
        val solidOther = compositeColors(other, background)
        val otherWorks = text == ink && solidOther != fill && contrast(ink, solidOther) >= 4.5
        val highlight = readable(accent, background, 3.0)
        return copy(
            key = fill,
            other = if (otherWorks) solidOther else mix(fill, text, 0.1f),
            pressed = readable(pressed, text, 3.0),
            ink = text,
            quiet = readable(quiet, background, 4.5),
            accent = highlight,
            onAccent = readable(onAccent, highlight, 4.5),
            icons = readable(icons, background, 3.0),
        )
    }
}

/** The panels are ordinary Compose, in the keyboard's colours. */
@Composable
fun KeyboardTheme(chosen: Colors, content: @Composable () -> Unit) {
    val colors = chosen.onBackground()
    val base = if (colors.dark) darkColorScheme() else lightColorScheme()
    val scheme = base.copy(
        primary = Color(colors.accent),
        onPrimary = Color(colors.onAccent),
        primaryContainer = Color(colors.pressed),
        onPrimaryContainer = Color(colors.ink),
        secondaryContainer = Color(colors.other),
        onSecondaryContainer = Color(colors.ink),
        background = Color(colors.background),
        onBackground = Color(colors.ink),
        surface = Color(colors.background),
        onSurface = Color(colors.ink),
        onSurfaceVariant = Color(colors.quiet),
        surfaceContainer = Color(colors.key),
        surfaceContainerHigh = Color(colors.over),
        surfaceContainerHighest = Color(colors.other),
        outline = Color(colors.quiet),
        outlineVariant = Color(colors.other),
    )
    MaterialTheme(scheme, content = content)
}
