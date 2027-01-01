package app.clippond.keyboard.themes

import app.clippond.R
import app.clippond.keyboard.look.Colors
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.settings.OwnTheme
import app.clippond.keyboard.settings.Theme

/** Uses a new theme that starts with these colours. */
fun KeyboardSettings.withNewTheme(name: String, colors: Colors): KeyboardSettings {
    val number = (ownThemes.maxOfOrNull { it.number } ?: 0) + 1
    val names = ownThemes.map { it.name }
    val free = generateSequence(1) { it + 1 }.map { if (it == 1) name else "$name $it" }.first { it !in names }
    return copy(ownThemes = ownThemes + OwnTheme(number, free, colors), ownTheme = number)
}

/** Whichever is in use by now, as saving comes a moment later. A theme without a name keeps its last one. */
fun KeyboardSettings.save(theme: OwnTheme) = copy(
    ownThemes = ownThemes.map { if (it.number == theme.number) theme.copy(name = theme.name.ifBlank { it.name }) else it },
)

/** Changes the one in use. */
fun KeyboardSettings.changeOwn(how: OwnTheme.() -> OwnTheme) =
    copy(ownThemes = ownThemes.map { if (it.number == ownTheme) it.how() else it })

/** Goes back to the ready-made theme that was used last. */
fun KeyboardSettings.withoutOwn() = copy(ownThemes = ownThemes.filter { it.number != ownTheme }, ownTheme = null)

val Theme.label get() = when (this) {
    Theme.SYSTEM -> R.string.set_theme_system
    Theme.LIGHT -> R.string.set_theme_light
    Theme.DARK -> R.string.set_theme_dark
    Theme.BLACK -> R.string.set_theme_black
    Theme.WALLPAPER -> R.string.set_theme_wallpaper
    Theme.CONTRAST -> R.string.set_theme_contrast
    Theme.BLUE -> R.string.set_accent_blue
    Theme.TEAL -> R.string.set_accent_teal
    Theme.GREEN -> R.string.set_accent_green
    Theme.SAND -> R.string.theme_sand
    Theme.ORANGE -> R.string.set_accent_orange
    Theme.RED -> R.string.theme_red
    Theme.PINK -> R.string.set_accent_pink
    Theme.PURPLE -> R.string.set_accent_purple
    Theme.DAWN -> R.string.theme_dawn
    Theme.SKY -> R.string.theme_sky
    Theme.MEADOW -> R.string.theme_meadow
    Theme.DUSK -> R.string.theme_dusk
    Theme.LAGOON -> R.string.theme_lagoon
    Theme.MIDNIGHT -> R.string.theme_midnight
    Theme.MOSS -> R.string.theme_moss
    Theme.CANDY -> R.string.theme_candy
    Theme.PAPER -> R.string.theme_paper
    Theme.TYPEWRITER -> R.string.theme_typewriter
    Theme.TERMINAL -> R.string.theme_terminal
    Theme.SUNNY -> R.string.theme_sunny
}

/** The others have only their own colours. */
val KeyboardSettings.takesAccent
    get() = ownTheme == null && theme in setOf(Theme.SYSTEM, Theme.LIGHT, Theme.DARK, Theme.BLACK)
