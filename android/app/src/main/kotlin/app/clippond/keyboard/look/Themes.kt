package app.clippond.keyboard.look

import android.content.Context
import android.content.res.Configuration
import app.clippond.keyboard.settings.Accent
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.settings.Theme
import app.clippond.keyboard.settings.Version

/** The colours for these settings on this phone, right now if nothing else is asked for. */
fun colorsFor(context: Context, settings: KeyboardSettings, night: Boolean = context.isNight): Colors {
    val accent = settings.accent
    val dark = if (settings.version == Version.AS_PHONE) night else settings.version == Version.DARK
    settings.own?.let { return it.colors }
    return when (settings.theme) {
        Theme.SYSTEM -> if (night) dark(accent) else light(accent)
        Theme.LIGHT -> light(accent)
        Theme.DARK -> dark(accent)
        Theme.BLACK -> black(accent)
        Theme.CONTRAST -> if (night) CONTRAST_DARK else CONTRAST_LIGHT
        Theme.WALLPAPER -> if (night) wallpaperDark(context) else wallpaperLight(context)
        Theme.BLUE -> tinted(258f, dark)
        Theme.TEAL -> tinted(200f, dark)
        Theme.GREEN -> tinted(145f, dark)
        Theme.SAND -> tinted(88f, dark, strength = 0.7f)
        Theme.ORANGE -> tinted(55f, dark)
        Theme.RED -> tinted(24f, dark, strength = 1.5f)
        Theme.PINK -> tinted(355f, dark)
        Theme.PURPLE -> tinted(305f, dark)
        Theme.DAWN -> DAWN
        Theme.SKY -> SKY
        Theme.MEADOW -> MEADOW
        Theme.DUSK -> DUSK
        Theme.LAGOON -> LAGOON
        Theme.MIDNIGHT -> MIDNIGHT
        Theme.MOSS -> MOSS
        Theme.CANDY -> CANDY
        Theme.PAPER -> PAPER
        Theme.TYPEWRITER -> TYPEWRITER
        Theme.TERMINAL -> TERMINAL
        Theme.SUNNY -> SUNNY
    }
}

private val Context.isNight
    get() = resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES

private fun light(accent: Accent) = Colors(
    background = color(0xE4E6EB),
    key = color(0xFFFFFF),
    other = color(0xCDD1D9),
    pressed = color(0xABB3C1),
    ink = color(0x16181C),
    quiet = color(0x585D67),
    accent = color(accent.onLight),
    onAccent = color(0xFFFFFF),
)

private fun dark(accent: Accent) = Colors(
    background = color(0x1B1D21),
    key = color(0x3A3E45),
    other = color(0x292C32),
    pressed = color(0x585E69),
    ink = color(0xF1F2F4),
    quiet = color(0xB4B9C3),
    accent = color(accent.onDark),
    onAccent = color(0x10131A),
)

/** All keys look the same, also shift and enter. */
private fun black(accent: Accent) = Colors(
    background = color(0x000000),
    key = color(0x111214),
    other = color(0x111214),
    pressed = color(0x3C4048),
    ink = color(0xF1F2F4),
    quiet = color(0xA6ABB5),
    accent = color(accent.onDark),
    onAccent = color(0x10131A),
    enter = color(0x111214),
    onEnter = color(accent.onDark),
    style = KeyStyle(roundEnter = false),
)

/** Nothing here is weaker than 7 to 1. */
private val CONTRAST_LIGHT = Colors(
    background = color(0xFFFFFF),
    key = color(0xFFFFFF),
    other = color(0xE3E3E3),
    pressed = color(0xFFE169),
    ink = color(0x000000),
    quiet = color(0x2B2B2B),
    accent = color(0x003C9E),
    onAccent = color(0xFFFFFF),
    style = KeyStyle(outline = 1),
)

private val CONTRAST_DARK = Colors(
    background = color(0x000000),
    key = color(0x000000),
    other = color(0x262626),
    pressed = color(0x7A5B00),
    ink = color(0xFFFFFF),
    quiet = color(0xE4E4E4),
    accent = color(0xFFD83D),
    onAccent = color(0x000000),
    style = KeyStyle(outline = 1),
)

private fun wallpaperLight(context: Context) = Colors(
    background = context.getColor(android.R.color.system_neutral2_100),
    key = context.getColor(android.R.color.system_neutral1_10),
    other = context.getColor(android.R.color.system_accent2_200),
    pressed = context.getColor(android.R.color.system_accent1_300),
    ink = context.getColor(android.R.color.system_neutral1_900),
    quiet = context.getColor(android.R.color.system_neutral2_700),
    accent = context.getColor(android.R.color.system_accent1_600),
    onAccent = context.getColor(android.R.color.system_accent1_0),
)

private fun wallpaperDark(context: Context) = Colors(
    background = context.getColor(android.R.color.system_neutral1_900),
    key = context.getColor(android.R.color.system_neutral2_700),
    other = context.getColor(android.R.color.system_neutral2_800),
    pressed = context.getColor(android.R.color.system_accent2_600),
    ink = context.getColor(android.R.color.system_neutral1_50),
    quiet = context.getColor(android.R.color.system_neutral2_200),
    accent = context.getColor(android.R.color.system_accent1_200),
    onAccent = context.getColor(android.R.color.system_accent1_800),
)

private val Accent.onLight get() = when (this) {
    Accent.BLUE -> 0x1F5FD6
    Accent.TEAL -> 0x00707A
    Accent.GREEN -> 0x1B7440
    Accent.ORANGE -> 0xB04A00
    Accent.PINK -> 0xB8296B
    Accent.PURPLE -> 0x6A44C8
    Accent.GREY -> 0x4A4F59
}

private val Accent.onDark get() = when (this) {
    Accent.BLUE -> 0x9DBEFF
    Accent.TEAL -> 0x6FD6DF
    Accent.GREEN -> 0x7EDB9E
    Accent.ORANGE -> 0xFFB787
    Accent.PINK -> 0xFFB0CB
    Accent.PURPLE -> 0xCDBBFF
    Accent.GREY -> 0xC9CDD6
}

/** What the user picks an accent by. */
fun Accent.shown(dark: Boolean) = color(if (dark) onDark else onLight)

internal fun color(rgb: Int) = rgb or (0xFF shl 24)
