package app.clippond.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.Color

private val Light = lightColorScheme(
    primary = Color(0xFF1F5FD6),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFDCE6FB),
    onPrimaryContainer = Color(0xFF0C2F73),
    secondaryContainer = Color(0xFFE6E8EC),
    onSecondaryContainer = Color(0xFF1C1D20),
    background = Color.White,
    onBackground = Color(0xFF1C1D20),
    surface = Color.White,
    onSurface = Color(0xFF1C1D20),
    surfaceContainer = Color(0xFFF0F1F3),
    surfaceContainerHigh = Color(0xFFE8E9EC),
    surfaceContainerHighest = Color(0xFFE1E2E6),
    onSurfaceVariant = Color(0xFF5B5E66),
    outline = Color(0xFF7B7E86),
    outlineVariant = Color(0xFFD3D5DA),
)

private val Dark = darkColorScheme(
    primary = Color(0xFF9DBEFF),
    onPrimary = Color(0xFF062B6B),
    primaryContainer = Color(0xFF1C458F),
    onPrimaryContainer = Color(0xFFDCE6FB),
    secondaryContainer = Color(0xFF35373C),
    onSecondaryContainer = Color(0xFFE6E7EA),
    background = Color(0xFF141517),
    onBackground = Color(0xFFE6E7EA),
    surface = Color(0xFF141517),
    onSurface = Color(0xFFE6E7EA),
    surfaceContainer = Color(0xFF202225),
    surfaceContainerHigh = Color(0xFF292B2F),
    surfaceContainerHighest = Color(0xFF33353A),
    onSurfaceVariant = Color(0xFFA9ACB4),
    outline = Color(0xFF8A8D95),
    outlineVariant = Color(0xFF3B3D42),
)

/** Colours for how a device is doing. Words always say the same. */
@Immutable
data class StateColors(val good: Color, val unsure: Color)

val LocalStateColors = staticCompositionLocalOf { StateColors(Color.Unspecified, Color.Unspecified) }

@Composable
fun ClippondTheme(dark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    val states = when {
        dark -> StateColors(good = Color(0xFF4CD07D), unsure = Color(0xFFFFB057))
        else -> StateColors(good = Color(0xFF1E9E4A), unsure = Color(0xFFC46A00))
    }
    CompositionLocalProvider(LocalStateColors provides states) {
        MaterialTheme(colorScheme = if (dark) Dark else Light, content = content)
    }
}
