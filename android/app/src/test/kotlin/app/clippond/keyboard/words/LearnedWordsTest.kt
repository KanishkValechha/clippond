package app.clippond.keyboard.words

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class LearnedWordsTest {
    @get:Rule
    val folder = TemporaryFolder()

    private val file by lazy { File(folder.root, "words") }
    private val learned by lazy { LearnedWords(file) }
    private val engine by lazy { TestLists.engine("en", learned = learned) }

    @Test
    fun `a new word is known from the second time on`() {
        engine.learn("Zorbly")
        assertFalse(engine.knows("Zorbly"))
        assertEquals(emptyList<String>(), learned.all())
        engine.learn("Zorbly")
        assertTrue(engine.knows("Zorbly"))
        assertEquals(listOf("Zorbly"), learned.all())
        assertNull(engine.correct("Zorbly"))
        assertTrue("Zorbly" in engine.words("Zorb"))
        assertEquals("Zorbly", engine.correct("zorvly"))
    }

    @Test
    fun `once is enough for somebody who insists`() {
        engine
        learned.learn("Zorbly", emptyList(), sure = true)
        assertTrue(engine.knows("Zorbly"))
    }

    @Test
    fun `words of the lists get better, but are not listed`() {
        val before = engine.next(listOf("feed", "the"))
        assertFalse("quokka" in before)
        repeat(20) { learned.learn("quokka", listOf("the")) }
        assertTrue("quokka" in engine.next(listOf("feed", "the")).take(3))
        // "The" at the start of a sentence is no word of its own.
        repeat(3) { engine.learn("The") }
        assertFalse("The" in learned.all())
    }

    @Test
    fun `a forgotten word stays away until somebody insists`() {
        repeat(3) { engine.learn("Zorbly") }
        learned.forget("Zorbly")
        learned.forget("hello")
        repeat(3) { engine.learn("Zorbly") }
        assertEquals(emptyList<String>(), learned.all())
        assertFalse("Zorbly" in engine.words("Zorb"))
        assertFalse("hello" in engine.words("hell"))
        learned.learn("Zorbly", emptyList(), sure = true)
        assertEquals(listOf("Zorbly"), learned.all())
    }

    @Test
    fun `everything is there again after a restart`() {
        repeat(2) { engine.learn("Zorbly", "Mister") }
        repeat(2) { engine.learn("naïveté's") }
        learned.forget("hello")
        learned.flush()
        assertEquals(listOf("words"), folder.root.list()!!.toList())

        val again = LearnedWords(file)
        val next = TestLists.engine("en", learned = again)
        assertEquals(learned.all(), again.all())
        assertTrue("Zorbly" in next.next(listOf("Mister")).take(3))
        assertFalse("hello" in next.words("hell"))
    }

    @Test
    fun `erasing leaves nothing behind`() {
        repeat(2) { engine.learn("Zorbly", "Mister") }
        learned.forget("hello")
        learned.flush()
        learned.eraseAll()
        assertEquals(emptyList<String>(), folder.root.list()!!.toList())
        learned.flush()
        assertEquals("", file.readText())
        assertFalse(engine.knows("Zorbly"))
        assertTrue("hello" in engine.words("hell"))
    }

    @Test
    fun `a damaged file or folder costs no more than what it held`() {
        file.writeText("own\t2\tZorbly\nown\tx\ty\n\n\t\t\nown\t5\npair\t1\ta\nword\t3\t123\n")
        assertEquals(listOf("Zorbly"), LearnedWords(file).all())
        File(folder.root, "blocked").writeText("")
        LearnedWords(File(folder.root, "blocked/words")).apply { learn("Zorbly", emptyList(), sure = true) }.flush()
    }

    @Test
    fun `only so many words are kept`() {
        val letters = ('a'..'z').toList()
        for (a in letters) for (b in letters) for (c in letters.take(12)) learned.learn("$a$b${c}zq", listOf("$c$a"))
        assertTrue(learned.entries.size in 4000..5000)
    }

    private fun WordEngine.learn(word: String, vararg before: String) {
        knows(word)
        learned.learn(word, before.toList())
    }

    @Test
    fun `in private a learned word is not offered, but not taken for a mistake either`() {
        repeat(2) { engine.learn("Zorbly", "Mister") }
        fun found(typed: String, personal: Boolean) = engine.suggest(typed.map { Touch(it.code) }, listOf("Mister"), personal)
        assertTrue("Zorbly" in found("Zorb", personal = true).words)
        assertFalse("Zorbly" in found("Zorb", personal = false).words)
        assertFalse("Zorbly" in engine.next(listOf("Mister"), personal = false))
        assertNull(found("Zorbly", personal = false).correction)
    }

    @Test
    fun `a word that waited to be learned doesn't come after erasing`() {
        val before = learned.timesErased
        learned.eraseAll()
        learned.learn("Zorbly", emptyList(), sure = true, erased = before)
        assertEquals(emptyList<String>(), learned.all())
        // Nor one that shouldn't be suggested any more.
        learned.forget("zorbly", erased = before)
        repeat(2) { learned.learn("Zorbly", emptyList()) }
        assertEquals(listOf("Zorbly"), learned.all())
    }
}
