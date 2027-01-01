package app.clippond.keyboard.themes

import androidx.annotation.StringRes
import app.clippond.R
import app.clippond.keyboard.look.Colors
import app.clippond.keyboard.look.KeyFont
import app.clippond.keyboard.look.KeyStyle
import app.clippond.keyboard.look.Weight
import app.clippond.keyboard.look.mix
import app.clippond.keyboard.look.readable
import app.clippond.keyboard.settings.Choice
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.settings.Setting
import app.clippond.keyboard.settings.Slide
import app.clippond.keyboard.settings.Toggle

/** One colour of a theme. */
class ThemeColour(
    @param:StringRes val name: Int,
    val get: (Colors) -> Int,
    val set: Colors.(Int) -> Colors,
    val seeThrough: Boolean = false,
)

/** What can be changed on its own. The preview is tapped to get to most of them. */
enum class Part(
    @param:StringRes val title: Int,
    val colours: List<ThemeColour> = emptyList(),
    val settings: List<Setting> = emptyList(),
) {
    ALL(R.string.theme_all),
    BACKGROUND(
        R.string.theme_background,
        listOf(
            // One colour stays one colour, and two stay two when they meet on the way.
            ThemeColour(
                R.string.theme_background, Colors::background,
                { copy(background = it, lower = if (lower == background) it else lower.besides(it)) },
            ),
            ThemeColour(R.string.theme_lower, Colors::lower, { copy(lower = it, background = background.besides(it)) }),
        ),
        listOf(
            Toggle(
                R.string.theme_fade, { it.ownColors.lower != it.ownColors.background },
                { on -> colours { copy(lower = if (on) mix(background, accent, 0.35f) else background) } },
                note = R.string.theme_fade_note,
            ),
        ),
    ),
    LETTERS(
        R.string.theme_letters,
        listOf(
            ThemeColour(R.string.theme_key, Colors::key, { copy(key = it) }, seeThrough = true),
            ThemeColour(R.string.theme_ink, Colors::ink, { copy(ink = it) }),
            ThemeColour(R.string.theme_hints, Colors::quiet, { copy(quiet = it) }),
            ThemeColour(R.string.theme_pressed, Colors::pressed, { copy(pressed = it) }),
        ),
    ),
    OTHER(
        R.string.theme_other,
        listOf(
            ThemeColour(R.string.theme_key, Colors::other, { copy(other = it) }, seeThrough = true),
            ThemeColour(R.string.theme_other_ink, Colors::otherInk, { copy(otherInk = it) }),
        ),
    ),
    ENTER(
        R.string.theme_enter,
        listOf(
            ThemeColour(R.string.theme_key, Colors::enter, { copy(enter = it) }, seeThrough = true),
            ThemeColour(R.string.theme_enter_ink, Colors::onEnter, { copy(onEnter = it) }),
        ),
        listOf(Toggle(R.string.theme_round_enter, { it.style.roundEnter }, { style { copy(roundEnter = it) } })),
    ),
    BAR(
        R.string.theme_bar,
        listOf(
            ThemeColour(R.string.theme_icons, Colors::icons, { copy(icons = it) }),
            ThemeColour(
                R.string.theme_highlight, Colors::accent,
                { copy(accent = it, onAccent = readable(onAccent, it, 4.5)) },
            ),
        ),
    ),
    SHAPE(
        R.string.theme_shape,
        listOf(ThemeColour(R.string.theme_outline_colour, Colors::outline, { copy(outline = it) })),
        listOf(
            Slide(
                R.string.theme_corner, 0..28, 1, { it.style.corner }, { style { copy(corner = it) } },
                Slide.Measure.DP, lowest = R.string.theme_square,
            ),
            Slide(
                R.string.theme_gap, 0..12, 1, { it.style.gap }, { style { copy(gap = it) } },
                Slide.Measure.DP, lowest = R.string.set_none,
            ),
            Slide(
                R.string.theme_outline, 0..3, 1, { it.style.outline }, { style { copy(outline = it) } },
                Slide.Measure.DP, lowest = R.string.set_none,
            ),
            Slide(
                R.string.theme_depth, 0..5, 1, { it.style.depth }, { style { copy(depth = it) } },
                Slide.Measure.DP, lowest = R.string.theme_flat,
            ),
        ),
    ),
    FONT(
        R.string.theme_font,
        settings = listOf(
            Choice(R.string.theme_font, KeyFont.entries, KeyFont::label, { it.style.font }, { style { copy(font = it) } }),
            Choice(R.string.theme_weight, Weight.entries, Weight::label, { it.style.weight }, { style { copy(weight = it) } }),
        ),
    ),
}

/** This colour, or if it is the other one, one that nobody can tell from it. */
private fun Int.besides(other: Int) = if (this == other) this xor 1 else this

/** The editor shows only while there is one. */
private val KeyboardSettings.ownColors get() = checkNotNull(own).colors
private val KeyboardSettings.style get() = ownColors.style

private fun KeyboardSettings.colours(how: Colors.() -> Colors) = changeOwn { copy(colors = colors.how()) }
private fun KeyboardSettings.style(how: KeyStyle.() -> KeyStyle) = colours { copy(style = style.how()) }

private val KeyFont.label get() = when (this) {
    KeyFont.PLAIN -> R.string.theme_font_plain
    KeyFont.NARROW -> R.string.theme_font_narrow
    KeyFont.SERIF -> R.string.theme_font_serif
    KeyFont.TYPEWRITER -> R.string.theme_font_typewriter
    KeyFont.HANDWRITTEN -> R.string.theme_font_handwritten
}

private val Weight.label get() = when (this) {
    Weight.LIGHT -> R.string.theme_weight_light
    Weight.REGULAR -> R.string.theme_weight_regular
    Weight.MEDIUM -> R.string.theme_weight_medium
    Weight.BOLD -> R.string.theme_weight_bold
}
