package app.clippond.keyboard.settings

import app.clippond.keyboard.keys.Arrangement
import app.clippond.keyboard.keys.Language
import app.clippond.keyboard.look.Colors
import kotlinx.serialization.Serializable

/** Everything about the keyboard that the user can change. The defaults should suit most people. */
@Serializable
data class KeyboardSettings(
    // Look
    val theme: Theme = Theme.SYSTEM,
    val version: Version = Version.AS_PHONE,
    val accent: Accent = Accent.BLUE,
    val ownThemes: List<OwnTheme> = emptyList(),
    /** The number of the one that is used instead of [theme]. */
    val ownTheme: Int? = null,
    /** Whether the user's picture is behind the keys. */
    val photo: Boolean = false,
    /** How much the picture is covered, in percent, so that the letters can be read. */
    val photoDim: Int = 40,
    /** Another number for each picture, so that whoever shows it loads the new one. */
    val photoNumber: Int = 0,
    val keyBorders: Boolean = true,
    /** In percent of the usual size. */
    val height: Int = 100,
    val textSize: Int = 100,
    /** Room below the keys, in dp. */
    val bottomGap: Int = 0,
    val numberRow: Boolean = false,
    val hints: Boolean = true,
    val shape: Shape = Shape.FULL,

    // Typing
    val suggestions: Boolean = true,
    val autocorrect: Boolean = true,
    val nextWords: Boolean = true,
    val swipe: Boolean = true,
    val swipeTrail: Boolean = true,
    val capitals: Boolean = true,
    val doubleSpace: Boolean = true,
    val spaceAfterWord: Boolean = true,
    val learn: Boolean = true,
    val shortcuts: Map<String, String> = emptyMap(),

    // Touch
    val vibration: Boolean = true,
    /** In percent. 0 leaves it to the phone. */
    val vibrationStrength: Int = 0,
    val sound: Boolean = false,
    val soundVolume: Int = 50,
    val popup: Boolean = true,
    val longPressMs: Int = 300,
    val holdSpace: HoldSpace = HoldSpace.CURSOR,
    /** Moves the cursor without holding first. */
    val slideOnSpace: Boolean = true,
    val slideOnDelete: Boolean = true,

    // Languages
    val languages: List<Language> = emptyList(),
    val arrangements: Map<Language, Arrangement> = emptyMap(),
    /** The one on the space bar, if it isn't the first. */
    val language: Language? = null,
    /** Suggest words of all chosen languages, whichever is on the space bar. */
    val mixLanguages: Boolean = true,

    // The bar above the keys, in this order
    val tools: List<Tool> = listOf(Tool.CLIPS, Tool.EMOJI, Tool.EDIT, Tool.VOICE, Tool.SETTINGS),
    /** An emoji key instead of the comma, which moves to a long press. */
    val emojiKey: Boolean = false,

    // Clipboard
    val sendCopies: Boolean = true,
    val keepClips: Boolean = true,
    val keepImages: Boolean = true,
    val keepFor: KeepFor = KeepFor.MONTH,
    val offerCopied: Boolean = true,

    // Emoji
    /** 0 is yellow, 1 to 5 go from light to dark. */
    val skinTone: Int = 0,
    val emojiSize: Int = 100,

    /** Nothing is learned and no clip is kept until it is turned off. */
    val private: Boolean = false,
) {
    val own get() = ownThemes.find { it.number == ownTheme }
}

/**
 * Without what changes nothing about how the keyboard is made: the language on the space bar, whether
 * clips are kept, the names of themes, and themes not in use. After any other change it is made anew,
 * and that closes an open panel. The history is turned on in one, which then has to stay to show that
 * it worked. A theme can be named with this very keyboard.
 */
internal fun KeyboardSettings.forView() =
    copy(language = null, keepClips = true, ownThemes = listOfNotNull(own?.copy(name = "")))

@Serializable enum class Theme(val group: ThemeGroup) {
    SYSTEM(ThemeGroup.EVERYDAY), LIGHT(ThemeGroup.EVERYDAY), DARK(ThemeGroup.EVERYDAY),
    BLACK(ThemeGroup.EVERYDAY), WALLPAPER(ThemeGroup.EVERYDAY), CONTRAST(ThemeGroup.EVERYDAY),

    BLUE(ThemeGroup.COLOURS), TEAL(ThemeGroup.COLOURS), GREEN(ThemeGroup.COLOURS), SAND(ThemeGroup.COLOURS),
    ORANGE(ThemeGroup.COLOURS), RED(ThemeGroup.COLOURS), PINK(ThemeGroup.COLOURS), PURPLE(ThemeGroup.COLOURS),

    DAWN(ThemeGroup.GRADIENTS), SKY(ThemeGroup.GRADIENTS), MEADOW(ThemeGroup.GRADIENTS),
    DUSK(ThemeGroup.GRADIENTS), LAGOON(ThemeGroup.GRADIENTS), MIDNIGHT(ThemeGroup.GRADIENTS),

    MOSS(ThemeGroup.SPECIAL), CANDY(ThemeGroup.SPECIAL), PAPER(ThemeGroup.SPECIAL),
    TYPEWRITER(ThemeGroup.SPECIAL), TERMINAL(ThemeGroup.SPECIAL), SUNNY(ThemeGroup.SPECIAL)
}

enum class ThemeGroup { EVERYDAY, COLOURS, GRADIENTS, SPECIAL }

/** Which version of a theme from [ThemeGroup.COLOURS] is used. */
@Serializable enum class Version { AS_PHONE, LIGHT, DARK }

/** One that the user made. */
@Serializable
data class OwnTheme(val number: Int, val name: String, val colors: Colors)

@Serializable enum class Accent { BLUE, TEAL, GREEN, ORANGE, PINK, PURPLE, GREY }

/** How the keys are laid out on the screen. */
@Serializable enum class Shape { FULL, LEFT, RIGHT, SPLIT, FLOATING }

/** What a finger does that rests on the space bar. */
@Serializable enum class HoldSpace { CURSOR, LANGUAGES, SPACE }

@Serializable enum class Tool {
    CLIPS, EMOJI, STICKERS, EDIT, NUMBERS, VOICE, ONE_HAND, FLOAT, UNDO, REDO, SELECT_ALL, COPY, PASTE, PRIVATE,
    LANGUAGE, SETTINGS
}

@Serializable enum class KeepFor(val hours: Long?) {
    HOUR(1), DAY(24), WEEK(24 * 7), MONTH(24 * 30), ALWAYS(null)
}
