package app.clippond.keyboard.emoji

import android.app.Application
import androidx.test.core.app.ApplicationProvider.getApplicationContext
import app.clippond.keyboard.keys.Language
import app.clippond.keyboard.keys.Language.ENGLISH
import app.clippond.keyboard.keys.Language.FRENCH
import app.clippond.keyboard.keys.Language.GERMAN
import app.clippond.keyboard.keys.Language.HINGLISH
import app.clippond.keyboard.keys.Language.SPANISH
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** Everything here is about the files the app ships. */
@RunWith(RobolectricTestRunner::class)
class EmojiBookTest {
    private val context = getApplicationContext<Application>()
    private val finder = EmojiFinder(context, EmojiFont(context) { true })

    private fun book(vararg languages: Language) = runBlocking {
        finder.loadNames(languages.asList())
        finder.book.value!!
    }

    private fun search(text: String, vararg languages: Language) =
        book(*languages).search(text, languages.asList()).map(Emoji::text)

    @Test
    fun `every group and language is there`() {
        val book = book(*Language.entries.toTypedArray())
        assertEquals(EmojiGroup.entries, book.groups.keys.toList())
        assertTrue(book.emoji.size > 1900)
        for (language in Language.entries) {
            for (emoji in book.emoji) assertTrue("$language ${emoji.text}", book.name(emoji.text, language).isNotBlank())
        }
    }

    @Test
    fun `what people mean comes first`() {
        assertEquals("❤️", search("love", ENGLISH).first())
        assertEquals("🍕", search("pizza", ENGLISH).first())
        assertEquals("🐶", search("dog", ENGLISH).first())
        assertEquals("🎂", search("birthday", ENGLISH).first())
        assertEquals("🙂", search(":)", ENGLISH).first())
        assertEquals("🇩🇪", search("germany", ENGLISH).first())
        assertEquals("👍", search("thumbs up", ENGLISH).first())
        assertEquals("❤️", search("heart", ENGLISH).first())
        assertEquals("❤️", search("corazon", SPANISH).first())
        assertEquals("❤️", search("coeur", FRENCH).first())
    }

    @Test
    fun `the start of a word is enough, in any order`() {
        assertEquals("🍕", search("piz", ENGLISH).first())
        assertTrue("😻" in search("eyes cat", ENGLISH).take(3))
        assertTrue("❤️" in search("lov", ENGLISH).take(3))
    }

    @Test
    fun `accents, case and one wrong letter don't matter`() {
        assertEquals("☕", search("Cafe", FRENCH).first())
        assertEquals("☕", search("CAFÉ", SPANISH).first())
        assertEquals("🍕", search("pizzza", ENGLISH).first())
        assertEquals("🐘", search("elephnat", ENGLISH).first())
        assertTrue(search("fussball", GERMAN).first() == "⚽")
        assertEquals(emptyList<String>(), search("qqqqqq", ENGLISH))
    }

    @Test
    fun `all chosen languages are searched`() {
        assertEquals("🐶", search("hund", GERMAN, ENGLISH).first())
        assertEquals("🐶", search("dog", GERMAN, ENGLISH).first())
        assertEquals(emptyList<String>(), search("schmetterling", ENGLISH))
    }

    @Test
    fun `a typed word has its emoji only if it is clear`() {
        book(ENGLISH, GERMAN)
        fun forWord(word: String, vararg languages: Language) = finder.forWord(word, languages.asList())
        assertEquals(listOf("🍕"), forWord("pizza", ENGLISH))
        assertEquals(listOf("🍕"), forWord("Pizzas", ENGLISH))
        assertEquals("🐶", forWord("Hund", GERMAN).first())
        for (word in "the and new time face back up on to with one right not i you water".split(' ')) {
            assertEquals(word, emptyList<String>(), forWord(word, ENGLISH))
        }
        assertEquals(emptyList<String>(), forWord("hund", ENGLISH))
    }

    @Test
    fun `Hinglish has its own words, and those of English`() {
        val book = book(HINGLISH, ENGLISH)
        fun forWord(word: String) = finder.forWord(word, listOf(ENGLISH, HINGLISH)).firstOrNull()
        assertEquals("😊", forWord("khush"))
        assertEquals("☔", finder.forWord("barish", listOf(ENGLISH, HINGLISH)).last())
        assertEquals("🍕", forWord("pizza"))
        assertEquals("☀️", finder.forWord("sun", listOf(ENGLISH)).first())
        assertEquals("🏠", book.search("ghar", listOf(HINGLISH, ENGLISH)).first().text)
        for (word in "hai kya nahi main aur ek ko mein hi sun diya sari".split(' ')) assertEquals(word, null, forWord(word))
    }

    @Test
    fun `an emoji for a word comes in the user's skin tone`() {
        book(ENGLISH)
        assertEquals("👍🏽", finder.forWord("okay", listOf(ENGLISH)) { it.inTone(3) }.first())
    }

    @Test
    fun `skin tones are known by name`() {
        val book = book(ENGLISH, GERMAN)
        assertEquals("waving hand, medium skin tone", book.name("👋🏽", ENGLISH))
        assertEquals("winkende Hand, mittlere Hautfarbe", book.name("👋🏽", GERMAN))
        assertEquals("handshake, dark skin tone, light skin tone", book.name("🫱🏿‍🫲🏻", ENGLISH))
    }

    @Test
    fun `two people have all pairs of tones`() {
        val shake = book(ENGLISH).find("🤝🏽")!!
        assertEquals(26, shake.forms().toSet().size)
        assertEquals("🤝🏻", shake.forms()[1])
        assertEquals("🫱🏻‍🫲🏼", shake.forms()[2])
        assertEquals(6, book(ENGLISH).find("👋")!!.forms().size)
        assertEquals(1, book(ENGLISH).find("🍕")!!.forms().size)
    }

    @Test
    fun `emoji the font lacks are nowhere`() {
        val lacking = EmojiFinder(context, EmojiFont(context) { it != "🍕" && it != "👋🏻" })
        runBlocking { lacking.loadNames(listOf(ENGLISH)) }
        val book = lacking.book.value!!
        assertEquals(null, book.find("🍕"))
        assertEquals(emptyList<String>(), lacking.forWord("pizza", listOf(ENGLISH)))
        assertEquals("👋", book.find("👋")!!.inTone(1))
        // The names still belong to the right ones.
        assertEquals("hamburger", book.name("🍔", ENGLISH))
    }

    @Test
    fun `a search works if the font lacks the last emoji`() {
        val last = context.assets.open("emoji/list.txt").bufferedReader().use { it.readLines() }.last()
        assertEquals("🏴󠁧󠁢󠁷󠁬󠁳󠁿", last)
        val lacking = EmojiFinder(context, EmojiFont(context) { it != last })
        runBlocking { lacking.loadNames(listOf(ENGLISH)) }
        val book = lacking.book.value!!
        assertEquals(emptyList<String>(), book.search("wales", listOf(ENGLISH)).map(Emoji::text))
        // With a typing mistake, too.
        assertEquals(emptyList<String>(), book.search("walse", listOf(ENGLISH)).map(Emoji::text))
        assertEquals("🇩🇪", book.search("flag germany", listOf(ENGLISH)).first().text)
    }

    @Test
    fun `it is quick`() {
        val book = book(ENGLISH, GERMAN)
        val languages = listOf(ENGLISH, GERMAN)
        repeat(2000) { book.forWord("pizza", languages) }
        val start = System.nanoTime()
        repeat(1000) { book.forWord("birthday", languages) }
        val each = (System.nanoTime() - start) / 1000
        assertTrue("$each ns", each < 100_000)
    }
}
