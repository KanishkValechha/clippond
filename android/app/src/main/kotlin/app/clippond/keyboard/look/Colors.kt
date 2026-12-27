package app.clippond.keyboard.look

import androidx.annotation.ColorInt
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color

/** What the keyboard is painted with. The keys use these as they are, and the panels through [KeyboardTheme]. */
@Immutable
data class Colors(
    val dark: Boolean,
    @param:ColorInt val background: Int,
    @param:ColorInt val key: Int,
    /** Shift, delete and the like. */
    @param:ColorInt val other: Int,
    @param:ColorInt val pressed: Int,
    @param:ColorInt val ink: Int,
    /** Hints in the corner of a key, and text that matters less. */
    @param:ColorInt val quiet: Int,
    @param:ColorInt val accent: Int,
    @param:ColorInt val onAccent: Int,
)

/** The panels are ordinary Compose, in the keyboard's colours. */
@Composable
fun KeyboardTheme(colors: Colors, content: @Composable () -> Unit) {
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
        surfaceContainerHigh = Color(colors.key),
        surfaceContainerHighest = Color(colors.other),
        outline = Color(colors.quiet),
        outlineVariant = Color(colors.other),
    )
    MaterialTheme(scheme, content = content)
}
