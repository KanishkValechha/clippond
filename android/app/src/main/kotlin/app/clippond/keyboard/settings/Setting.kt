package app.clippond.keyboard.settings

import android.net.Uri
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import app.clippond.R
import app.clippond.keyboard.themes.Part

/** One thing to set. Its page and the search show the same one. */
sealed class Setting(
    @param:StringRes val name: Int,
    /** Said only where the name isn't enough. */
    @param:StringRes val note: Int?,
    /** Other words that somebody may search for. */
    @param:StringRes val alsoCalled: Int?,
    /** While this is false it changes nothing, and is greyed. */
    val works: (KeyboardSettings) -> Boolean,
)

class Toggle(
    name: Int,
    val get: (KeyboardSettings) -> Boolean,
    val set: KeyboardSettings.(Boolean) -> KeyboardSettings,
    note: Int? = null,
    alsoCalled: Int? = null,
    works: (KeyboardSettings) -> Boolean = { true },
) : Setting(name, note, alsoCalled, works)

class Slide(
    name: Int,
    val range: IntRange,
    val step: Int,
    val get: (KeyboardSettings) -> Int,
    val set: KeyboardSettings.(Int) -> KeyboardSettings,
    val measure: Measure = Measure.PERCENT,
    /** Said instead of the lowest number. */
    @param:StringRes val lowest: Int? = null,
    note: Int? = null,
    alsoCalled: Int? = null,
    works: (KeyboardSettings) -> Boolean = { true },
) : Setting(name, note, alsoCalled, works) {
    enum class Measure(@param:StringRes val format: Int) {
        PERCENT(R.string.set_percent), DP(R.string.set_dp), MILLISECONDS(R.string.set_milliseconds)
    }
}

class Choice<T>(
    name: Int,
    val options: List<T>,
    val label: (T) -> Int,
    val get: (KeyboardSettings) -> T,
    val set: KeyboardSettings.(T) -> KeyboardSettings,
    /** Shown as round patches of colour instead of words. */
    val colour: ((T, dark: Boolean) -> Color)? = null,
    note: Int? = null,
    alsoCalled: Int? = null,
    works: (KeyboardSettings) -> Boolean = { true },
) : Setting(name, note, alsoCalled, works)

/** Anything else. The search only leads to its page. */
class Own(
    name: Int,
    note: Int? = null,
    alsoCalled: Int? = null,
    works: (KeyboardSettings) -> Boolean = { true },
    val content: @Composable (KeyboardSettings, PageActions) -> Unit,
) : Setting(name, note, alsoCalled, works)

class Group(@param:StringRes val heading: Int?, vararg val settings: Setting)

typealias Change = (KeyboardSettings.() -> KeyboardSettings) -> Unit

/** What the pages can do, and what they show of the other parts of the keyboard. */
class PageActions(
    val change: Change,
    val reset: () -> Unit,
    val open: (KeyboardPage) -> Unit,
    val setUp: () -> Unit,
    /** False if the picture can't be used. */
    val takePhoto: suspend (Uri) -> Boolean,
    val removePhoto: () -> Unit,
    val eraseClips: () -> Unit,
    val learnedWords: suspend () -> List<String>,
    val forget: (String) -> Unit,
    val forgetAll: () -> Unit,
    /** Tells which part of it is tapped. */
    val preview: @Composable (KeyboardSettings, onTap: ((Part) -> Unit)?) -> Unit,
)
