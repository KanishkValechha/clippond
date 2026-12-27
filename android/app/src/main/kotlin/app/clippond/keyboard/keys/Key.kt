package app.clippond.keyboard.keys

import androidx.annotation.DrawableRes

/** What a key does when it is tapped. */
sealed interface Does {
    /** Types this. A letter counts towards the word that is being typed. */
    data class Type(val text: String) : Does
    data class Show(val page: Page) : Does
    data class Edit(val how: EditKey) : Does
    data object Shift : Does
    data object Delete : Does
    data object Enter : Does
    data object Space : Does
    data object Emoji : Does
    data object NextLanguage : Does
}

/** The boards somebody can go to. */
enum class Page { LETTERS, SYMBOLS, MORE_SYMBOLS, MATH, NUMBERS, PHONE, EDIT }

/** Moving and changing text without typing any. */
enum class EditKey { LEFT, RIGHT, UP, DOWN, START, END, SELECT, SELECT_ALL, CUT, COPY, PASTE, UNDO, REDO }

enum class Look { LETTER, OTHER, MAIN, SPACE, HIDDEN }

/** One key. Its width counts in letter keys. */
data class Key(
    val does: Does,
    val label: String = (does as? Does.Type)?.text.orEmpty(),
    @param:DrawableRes val icon: Int = 0,
    /** What a long press offers, the most likely one first. */
    val more: List<String> = emptyList(),
    /** Shown small in the corner. A long press types it. */
    val hint: String? = null,
    /** With shift, if that is not simply the capital letter. */
    val shifted: String? = null,
    val width: Float = 1f,
    val look: Look = Look.LETTER,
) {
    val isLetter get() = does is Does.Type && look == Look.LETTER && does.text.codePointAt(0).let(Character::isLetter)
}
