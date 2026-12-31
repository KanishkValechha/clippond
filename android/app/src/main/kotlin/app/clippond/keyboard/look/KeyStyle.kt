package app.clippond.keyboard.look

import android.graphics.Typeface
import androidx.compose.runtime.Immutable
import kotlinx.serialization.Serializable

/** The form of the keys and of what is written on them. In dp. */
@Immutable
@Serializable
data class KeyStyle(
    val corner: Int = 7,
    val gap: Int = 5,
    val outline: Int = 0,
    /** How high a key stands. It goes down when it is pressed. */
    val depth: Int = 0,
    val roundEnter: Boolean = true,
    val font: KeyFont = KeyFont.PLAIN,
    val weight: Weight = Weight.REGULAR,
) {
    fun typeface(): Typeface = Typeface.create(Typeface.create(font.family, Typeface.NORMAL), weight.number, false)
}

/** Fonts that Android brings. A phone without one of them shows its plain one. */
@Serializable
enum class KeyFont(val family: String?) {
    PLAIN(null), NARROW("sans-serif-condensed"), SERIF("serif"), TYPEWRITER("monospace"), HANDWRITTEN("casual")
}

@Serializable
enum class Weight(val number: Int) { LIGHT(300), REGULAR(400), MEDIUM(500), BOLD(700) }
