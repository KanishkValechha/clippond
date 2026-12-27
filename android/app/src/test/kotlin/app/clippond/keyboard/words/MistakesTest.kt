package app.clippond.keyboard.words

import org.junit.Assert.assertTrue
import org.junit.Test

/** Real mistakes at the start of a field. The floors are what the engine reached, and only ever go up. */
class MistakesTest {
    @Test
    fun `most real mistakes are corrected`() {
        val floors = mapOf("en" to 216, "de" to 69, "fr" to 66, "es" to 54, "it" to 61, "pt" to 60)
        for ((language, floor) in floors) {
            val engine = TestLists.engine(language)
            val all = Mistakes.of.getValue(language)
            val wrong = all.filter { (typed, meant) -> (engine.correct(typed) ?: typed) != meant }
            assertTrue("$language: ${all.size - wrong.size} of ${all.size} right, not ${wrong.map { it[0] }}", all.size - wrong.size >= floor)
        }
    }
}

/** What a keyboard without touch positions would put in place of `typed`. */
fun WordEngine.correct(typed: String, vararg before: String): String? = suggest(typed.map { Touch(it.code) }, before.toList()).correction

fun WordEngine.words(typed: String, vararg before: String): List<String> = suggest(typed.map { Touch(it.code) }, before.toList()).words
