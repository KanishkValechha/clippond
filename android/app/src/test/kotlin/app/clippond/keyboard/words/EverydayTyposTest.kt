package app.clippond.keyboard.words

import org.junit.Assert.assertEquals
import org.junit.Test

/** What everybody expects of a keyboard, with touches in the middle of the keys. */
class EverydayTyposTest {
    private val typos = mapOf(
        "teh" to "the", "adn" to "and", "waht" to "what", "hte" to "the", "thsi" to "this", "taht" to "that",
        "recieve" to "receive", "becuase" to "because", "dont" to "don't", "im" to "I'm", "wrld" to "world",
        "helo" to "hello",
    )

    @Test
    fun `are corrected at the start of a field, with the capital that a keyboard puts there`() =
        check(emptyList()) { it.replaceFirstChar(Char::uppercaseChar) }

    @Test
    fun `are corrected at the start in small letters`() = check(emptyList()) { it }

    @Test
    fun `are corrected within a sentence`() = check(listOf("I", "think")) { it }

    @Test
    fun `an apostrophe is missing, whatever the word before`() {
        val engine = TestLists.engine("en")
        for (before in listOf("there", "and", "but", "because", "ok")) {
            assertEquals(before, "I'm", engine.suggest(centred("im"), listOf(before)).correction)
        }
    }

    private fun check(before: List<String>, case: (String) -> String) {
        val engine = TestLists.engine("en")
        for ((typed, meant) in typos) for (touches in listOf(centred(case(typed)), case(typed).map { Touch(it.code) })) {
            assertEquals(typed, case(meant), engine.suggest(touches, before).correction)
        }
    }

    private fun centred(text: String) = text.map { letter ->
        val key = Layouts.qwerty.keyFor(letter)
        Touch(letter.code, Layouts.qwerty.x[key], Layouts.qwerty.y[key])
    }
}
