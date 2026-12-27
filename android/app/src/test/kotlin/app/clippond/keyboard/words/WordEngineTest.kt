package app.clippond.keyboard.words

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class WordEngineTest {
    private val english = TestLists.engine("en")

    @Test
    fun `the case that was typed stays`() {
        assertEquals("Hello", english.correct("Helo"))
        assertEquals("the", english.correct("teh", "is"))
        assertEquals("THE", english.correct("TEH", "THIS", "IS"))
        assertEquals("HELLO", english.correct("HELO", "OH"))
        assertEquals("Monday", english.correct("monday"))
    }

    @Test
    fun `words that are right or meant that way are left alone`() {
        for (typed in listOf("hello", "Hello", "colour", "color", "its", "well", "iPhnoe", "teH", "h3llo", "me@home", "and/ro", "NSTA")) {
            assertNull(typed, english.correct(typed))
        }
    }

    @Test
    fun `what comes before a hyphen is finished`() {
        assertEquals("well-known", english.correct("well-knwon"))
        assertTrue("half-price" in english.words("half-pric"))
    }

    @Test
    fun `a missing space comes back`() {
        assertEquals("thank you", english.words("thankyou").first())
        assertEquals("of course", english.correct("ofcourse"))
    }

    @Test
    fun `touch positions decide between neighbours`() {
        // The last touch is on r both times, once near t and once near e.
        val map = Layouts.qwerty
        fun type(x: Float): List<String> {
            val h = map.keyFor('h')
            val a = map.keyFor('a')
            return english.suggest(
                listOf(Touch('h'.code, map.x[h], map.y[h]), Touch('a'.code, map.x[a], map.y[a]), Touch('r'.code, x, 0.5f)), emptyList(),
            ).words
        }
        val nearT = type(3.95f)
        assertTrue(nearT.indexOf("hat") in 0..2)
        assertTrue(type(3.05f).indexOf("hat").let { it < 0 || it > nearT.indexOf("hat") })
    }

    @Test
    fun `the words before change what comes first`() {
        assertEquals("you", english.next(listOf("thank")).first())
        assertEquals("United", english.words("Uni", "the").first())
        assertNotEquals(english.next(listOf("good")), english.next(listOf("going")))
    }

    @Test
    fun `French and Italian words join`() {
        assertEquals("l'homme", TestLists.engine("fr").correct("lhomme"))
        assertEquals("dell'acqua", TestLists.engine("it").correct("dellacqua"))
        // Not alone, as nothing can follow after a space.
        assertFalse(TestLists.engine("fr").words("l").any { it.endsWith("'") })
    }

    @Test
    fun `accents come by themselves, and stay when they were typed`() {
        assertEquals("größer", TestLists.engine("de").correct("grösser", "ist"))
        assertEquals("está", TestLists.engine("es").words("está").first())
        assertEquals("não", TestLists.engine("pt").correct("nao"))
    }

    @Test
    fun `German compounds are no mistakes`() {
        val german = TestLists.engine("de")
        for (word in listOf("Geburtstagskuchen", "Küchenfenster", "Gartentisch")) assertNull(word, german.correct(word))
    }

    @Test
    fun `the first language is meant until the words say otherwise`() {
        val both = TestLists.engine("de", "en")
        val german = TestLists.list("de")
        assertTrue(both.next(emptyList()).take(3).all { german.contains(it) })
        val afterEnglish = both.next(listOf("I", "want", "to")).take(3)
        assertTrue(afterEnglish.toString(), afterEnglish.all { TestLists.list("en").contains(it) && !german.contains(it) })
        val again = both.next(listOf("ich", "habe", "das")).take(3)
        assertTrue(again.toString(), again.all { german.contains(it) })
    }

    @Test
    fun `mistakes in either of two languages are corrected`() {
        val both = TestLists.engine("de", "en")
        assertEquals("nicht", both.correct("nciht", "das", "ist"))
        assertEquals("because", both.correct("becuase", "I", "like", "it"))
        assertNull(both.correct("because"))
        assertNull(both.correct("nicht", "I", "like"))
    }

    @Test
    fun `swipes find doubled letters, accents and words that share a path`() {
        assertEquals("hello", swipe("en", "hello"))
        assertEquals("don't", swipe("en", "don't", "I"))
        assertEquals("für", swipe("de", "für", "danke"))
        assertEquals("j'ai", swipe("fr", "j'ai"))
        assertEquals("mañana", swipe("es", "mañana"))
    }

    private fun swipe(language: String, word: String, vararg before: String): String {
        val map = Layouts.of(language)
        val keys = map.bare(word).map { map.keyFor(it) }
        val path = ArrayList<Float>()
        for (i in 1 until keys.size) for (step in 0..10) {
            path += map.x[keys[i - 1]] + (map.x[keys[i]] - map.x[keys[i - 1]]) * step / 10
            path += map.y[keys[i - 1]] + (map.y[keys[i]] - map.y[keys[i - 1]]) * step / 10
        }
        return TestLists.engine(language).swipe(path.toFloatArray(), before.toList()).first()
    }

    @Test
    fun `odd input is harmless`() {
        assertTrue(english.suggest(emptyList(), emptyList()).words.isEmpty())
        assertNull(english.correct("x".repeat(100)))
        assertNull(english.correct("'"))
        assertNull(english.correct("-"))
        assertNull(english.correct("привет"))
        assertNull(english.suggest(listOf(Touch(0x1F600)), emptyList()).correction)
        assertTrue(english.next(listOf("", "?!", "x".repeat(100))).isNotEmpty())
        for (path in listOf(floatArrayOf(), floatArrayOf(1f), floatArrayOf(1f, 1f), FloatArray(40) { Float.NaN }, FloatArray(40) { 1e9f })) {
            english.swipe(path, emptyList())
        }
        val noKeys = WordEngine(listOf(TestLists.list("en")), LearnedWords(java.io.File("nothing/here")))
        assertEquals("the", noKeys.correct("teh"))
        assertTrue(noKeys.swipe(FloatArray(20) { it.toFloat() }, emptyList()).isEmpty())
        assertTrue(WordEngine(emptyList(), LearnedWords(java.io.File("nothing/here"))).next(emptyList()).isEmpty())
    }
}
