package app.clippond.keyboard.words

import java.io.File
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Slurs and vulgar words are never put in anybody's mouth. A failure names the number of the word, not the word. */
class HiddenWordsTest {
    @Test
    fun `are left alone but never suggested`() {
        for (language in TestLists.languages) {
            val engine = TestLists.engine(language)
            val hidden = hidden(language)
            assertTrue(language, hidden.size > 20)
            val all = hidden.values.mapTo(HashSet()) { it.lowercase() }
            for ((number, word) in hidden) {
                assertNull("$language $number", engine.correct(word))
                val shown = engine.words(word) + engine.words(word.dropLast(1)) + engine.next(listOf(word)) + engine.words(word + word.last())
                assertFalse("$language $number", shown.any { it.lowercase() in all || it.lowercase().split(' ').any(all::contains) })
            }
        }
    }

    @Test
    fun `are not suggested after somebody used them either`() {
        val learned = LearnedWords(File.createTempFile("learned", null).apply { deleteOnExit() })
        val engine = TestLists.engine("en", learned = learned)
        val (number, word) = hidden("en").entries.first { it.value.length > 3 }
        for (written in listOf(word, word.take(2).uppercase() + word.drop(2))) {
            repeat(5) { learned.learn(written, listOf("the")) }
            val shown = engine.words(word.dropLast(1), "the") + engine.next(listOf("the"))
            assertFalse("$number", shown.any { it.equals(word, ignoreCase = true) })
        }
    }

    @Test
    fun `all that Hinglish should hide are in its list, or they could be learned and suggested`() {
        val list = TestLists.list("hi-Latn")
        TestLists.hiddenInHinglish().forEachIndexed { i, word -> assertTrue("$i", list.hides(word)) }
    }

    @Test
    fun `are not half of a suggestion either`() {
        // German has some of them as words of its own.
        val engine = TestLists.engine("de", "hi-Latn")
        val hidden = TestLists.hiddenInHinglish()
        hidden.forEachIndexed { i, word ->
            assertFalse("$i", engine.words("am$word").any { word in it.lowercase().split(' ') })
        }
    }

    private fun hidden(language: String): Map<Int, String> {
        val list = TestLists.list(language)
        return (0 until list.size).filter { list.isHidden(list.place(it)) }.associateWith { list.text(list.place(it)) }
    }
}
