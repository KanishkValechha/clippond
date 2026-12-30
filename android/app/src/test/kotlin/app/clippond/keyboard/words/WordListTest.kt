package app.clippond.keyboard.words

import java.nio.ByteBuffer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class WordListTest {
    @Test
    fun `every word is found again where the list has it`() {
        for (language in TestLists.languages) {
            val list = TestLists.list(language)
            assertTrue(list.size >= 40_000)
            for (number in 0 until list.size) {
                val word = list.text(list.place(number))
                if (list.find(word) != number) throw AssertionError("$language $number")
            }
        }
    }

    @Test
    fun `common words come first and follow each other`() {
        val list = TestLists.list("en")
        assertTrue(list.find("the") < 10)
        assertTrue(list.cost(list.find("the")) < list.cost(list.find("rhythm")))
        val after = HashMap<Int, Float>()
        list.forFollowers(list.find("thank")) { word, cost -> after[word] = cost }
        assertEquals(list.find("you"), after.minBy { it.value }.key)
    }

    @Test
    fun `case and accents matter for what the list has`() {
        assertTrue(TestLists.list("en").contains("London"))
        assertFalse(TestLists.list("en").contains("london"))
        assertFalse(TestLists.list("en").contains("teh"))
        assertTrue(TestLists.list("de").contains("Straße"))
        assertTrue(TestLists.list("fr").contains("aujourd'hui"))
        assertTrue(TestLists.list("fr").contains("cœur"))
        assertFalse(TestLists.list("en").contains(""))
    }

    @Test
    fun `other files are refused`() {
        assertThrows(IllegalArgumentException::class.java) { WordList(ByteBuffer.allocate(4)) }
        assertThrows(IllegalArgumentException::class.java) { WordList(ByteBuffer.allocate(4000)) }
    }
}
