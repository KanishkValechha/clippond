package app.clippond.keyboard.words

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HinglishTest {
    private val hinglish = TestLists.engine("hi-Latn")

    @Test
    fun `different spellings of a word sound the same`() {
        for (same in listOf("theek thik", "zyada jyada", "nahi nahin", "kyun kyu", "bahar baahar", "accha acha achha")) {
            assertEquals(same, 1, same.split(' ').map(::soundOf).toSet().size)
        }
        for ((one, other) in listOf("mein" to "main", "hai" to "ho", "kar" to "ghar", "mera" to "tera")) {
            assertNotEquals("$one $other", soundOf(one), soundOf(other))
        }
    }

    @Test
    fun `no spelling is changed to another one`() {
        for (typed in "theek thik zyada jyada nahi nahin nhi kyu kyun kyo accha acha achha h hu hoon mujhe mjhe thoda".split(' ')) {
            assertNull(typed, hinglish.correct(typed))
            assertNull(typed, hinglish.correct(typed, "yaar", "kal"))
        }
        // Nor are vowels put back that somebody leaves out.
        assertNull(hinglish.correct("bs", "yaar"))
        assertNull(hinglish.correct("tmhara", "ye"))
        assertNull(hinglish.correct("Bs"))
        // Nor one that no list has.
        for (typed in "thiik zyadaa nahii kyuun".split(' ')) {
            assertFalse(typed, hinglish.knows(typed))
            assertNull(typed, hinglish.correct(typed, "ho"))
        }
    }

    @Test
    fun `other languages keep their right spelling`() {
        for ((typed, right) in listOf("tomorow" to "tomorrow", "realy" to "really", "untill" to "until")) {
            assertEquals(right, hinglish.correct(typed, "ho"))
        }
        // With the capital of a sentence's start as well, which no list has.
        assertEquals("The", hinglish.correct("Teh"))
        assertEquals("kommen", TestLists.engine("de", "hi-Latn").correct("komen", "wir"))
    }

    @Test
    fun `either language may follow the other`() {
        assertEquals("nahi", hinglish.correct("nahu", "this", "is", "not"))
        assertEquals("word", hinglish.correct("wrod", "yaar", "aaj", "bahut", "kaam"))
    }

    @Test
    fun `single letters stay, as many stand for a word`() {
        for (letter in 'a'..'z') if (letter != 'i') assertNull("$letter", hinglish.correct("$letter", "hai"))
    }

    @Test
    fun `slips are corrected in both languages`() {
        assertEquals("nahi", hinglish.correct("nahu", "mujhe", "pata"))
        assertEquals("kya", hinglish.correct("kua", "tum"))
        assertEquals("because", hinglish.correct("becuase", "I", "like", "it"))
        // Also with the capital of a sentence's start, but names stay.
        assertEquals("Nahi", hinglish.correct("Nahu"))
        assertEquals("Kya", hinglish.correct("Kua"))
        for (name in listOf("Hasan", "Mia", "Sue", "Kiran")) assertNull(name, hinglish.correct(name))
    }

    @Test
    fun `a rare word gives way to a common one that fits far better`() {
        assertTrue(hinglish.knows("gata"))
        assertEquals("gaya", hinglish.correct("gata", "ho"))
        // Not with a capital, as it may be a name, nor once somebody uses it.
        assertNull(hinglish.correct("Gata", "ho"))
        val learned = LearnedWords(File.createTempFile("learned", null).apply { deleteOnExit() })
        repeat(2) { learned.learn("gata", listOf("ho")) }
        repeat(2) { learned.learn("nahu", listOf("ho")) }
        val engine = TestLists.engine("hi-Latn", learned = learned)
        assertNull(engine.correct("gata", "ho"))
        // In private mode too, which only shows nothing learned.
        assertNull(engine.suggest("gata".map { Touch(it.code) }, listOf("ho"), personal = false).correction)
        assertNull(engine.suggest("Nahu".map { Touch(it.code) }, emptyList(), personal = false).correction)
    }

    @Test
    fun `chat words aren't taken for others that look alike`() {
        assertNull(hinglish.correct("tko"))
        assertNull(hinglish.correct("aari", "neend"))
    }

    @Test
    fun `next words come from both languages`() {
        assertTrue("raha" in hinglish.next(listOf("kya", "kar")).take(3))
        assertEquals("you", hinglish.next(listOf("thank")).first())
        assertTrue(hinglish.next(listOf("meeting")).take(3).any { TestLists.list("hi-Latn").contains(it) })
    }

    @Test
    fun `the spelling that somebody prefers comes first`() {
        assertEquals("nahi", hinglish.words("nah", "abhi").first())
        val learned = LearnedWords(File.createTempFile("learned", null).apply { deleteOnExit() })
        repeat(3) { learned.learn("nhi", listOf("abhi")) }
        val engine = TestLists.engine("hi-Latn", learned = learned)
        assertEquals("nhi", engine.words("nh", "abhi").first())
        assertEquals("nhi", engine.next(listOf("abhi")).first())
    }

    @Test
    fun `common words have no capital, though they are names in English`() {
        for (word in listOf("lena", "sa", "karen", "milo")) assertTrue(word, word in hinglish.words(word, "kya").take(3))
        for (name in listOf("I", "Delhi", "India", "China", "January")) {
            assertEquals(name, hinglish.correct(name.lowercase(), "kal"))
        }
    }

    @Test
    fun `a word that is vulgar in Hindi isn't suggested as an English one`() {
        val list = TestLists.list("hi-Latn")
        val both = (0 until list.size).filter { list.isHidden(list.place(it)) }.map { list.text(list.place(it)) }
            .filter { TestLists.list("en").contains(it.replaceFirstChar(Char::uppercase)) }
        assertTrue(both.isNotEmpty())
        // By number, so that a failure doesn't print the word.
        both.forEachIndexed { i, word ->
            val shown = hinglish.words(word.dropLast(1)) + hinglish.words(word.replaceFirstChar(Char::uppercase), "in")
            assertFalse("$i", shown.any { it.equals(word, ignoreCase = true) })
        }
    }

    @Test
    fun `English alone is as strict as ever`() {
        val english = TestLists.engine("en")
        assertFalse(english.knows("nahi"))
        assertEquals("the", english.correct("teh", "is"))
    }
}
