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
        val (number, word) = hidden("en").entries.first()
        repeat(5) { learned.learn(word, listOf("the")) }
        assertFalse("$number", word in engine.words(word.dropLast(1), "the") || word in engine.next(listOf("the")))
    }

    private fun hidden(language: String): Map<Int, String> {
        val list = TestLists.list(language)
        return (0 until list.size).filter { list.isHidden(list.place(it)) }.associateWith { list.text(list.place(it)) }
    }
}
