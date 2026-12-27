package app.clippond.keyboard.emoji

import androidx.annotation.StringRes
import androidx.compose.runtime.Immutable
import app.clippond.R

/** Unicode's groups, in its order. The names are also in `list.txt`. */
enum class EmojiGroup(@param:StringRes val title: Int, val icon: String) {
    SMILEYS(R.string.emoji_smileys, "😀"),
    PEOPLE(R.string.emoji_people, "👋"),
    ANIMALS(R.string.emoji_animals, "🐻"),
    FOOD(R.string.emoji_food, "🍔"),
    PLACES(R.string.emoji_places, "🚗"),
    ACTIVITIES(R.string.emoji_activities, "🏆"),
    OBJECTS(R.string.emoji_objects, "💡"),
    SYMBOLS(R.string.emoji_symbols, "💠"),
    FLAGS(R.string.emoji_flags, "🏁"),
}

/**
 * `index` is its place in Unicode's list. `one` has a `*` wherever the same skin tone
 * goes, and `two` has one for each of two people. Either is null if there is no such form.
 */
@Immutable
class Emoji(val index: Int, val text: String, val group: EmojiGroup, val one: String? = null, val two: String? = null) {
    /** 0 is yellow, 1 to 5 go from light to dark. */
    fun inTone(tone: Int): String = if (tone == 0 || one == null) text else one.replace(SLOT, TONES[tone - 1])

    /** All its forms, the yellow one first. Those for two people make a square of five by five. */
    fun forms(): List<String> = when {
        two != null -> listOf(text) + (1..5).flatMap { first -> (1..5).map { second -> forTwo(first, second) } }
        one != null -> (0..5).map(::inTone)
        else -> listOf(text)
    }

    private fun forTwo(first: Int, second: Int): String =
        if (first == second) {
            inTone(first)
        } else {
            two!!.replaceFirst(SLOT, TONES[first - 1]).replaceFirst(SLOT, TONES[second - 1])
        }

    companion object {
        private const val SLOT = "*"
        val TONES = listOf("🏻", "🏼", "🏽", "🏾", "🏿")

        /** The same for all forms of an emoji. */
        fun bare(text: String): String = TONES.fold(text) { left, tone -> left.replace(tone, "") }.replace("\uFE0F", "")
    }
}
