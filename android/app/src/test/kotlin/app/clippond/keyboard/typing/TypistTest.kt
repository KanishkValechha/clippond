package app.clippond.keyboard.typing

import android.text.InputType
import android.view.KeyEvent
import app.clippond.keyboard.settings.KeyboardSettings
import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class TypistTest {
    private var field = Field(capitals = InputType.TYPE_TEXT_FLAG_CAP_SENTENCES)
    private var settings = KeyboardSettings()
    private var time = 0L
    private var offer = Offer()
    private val editor = FakeEditor { field }
    private val words = FakeWords()
    private val typist = Typist(editor, words, { time }, { settings }, { offer = it }, {})

    @Before
    fun start() = start(field)

    private fun start(field: Field, locale: Locale = Locale.ENGLISH) {
        this.field = field
        typist.start(field, locale)
    }

    private fun type(text: String) {
        for (c in text) {
            time += 1000
            when (c) {
                ' ' -> typist.space()
                '\n' -> typist.enter()
                '<' -> typist.delete()
                else -> typist.type(c.toString())
            }
        }
    }

    private fun has(expected: String) = assertEquals(expected, editor.toString())

    @Test
    fun `a sentence gets its capital and its corrections`() {
        type("teh cat dont. helo")
        has("The cat don't. [Helo]|")
        type(" ")
        has("The cat don't. Helo |")
    }

    @Test
    fun `delete right after a correction brings back what was typed`() {
        type("a teh ")
        has("A the |")
        type("<")
        has("A teh |")
        assertEquals(listOf("teh"), words.sure)
        // From now on it is an ordinary delete.
        type("<")
        has("A [teh]|")
        type(" ")
        has("A teh |")
    }

    @Test
    fun `delete says when nothing was left, and the app still gets the key`() {
        assertFalse(typist.delete())
        assertEquals(listOf(KeyEvent.KEYCODE_DEL), editor.pressed)
        type("a teh ")
        // The correction, the space, three letters, the space and the last letter
        assertEquals(List(7) { true } + false + false, List(9) { typist.delete() })
        has("|")
        type("one two ")
        assertEquals(listOf(true, true, false), List(3) { typist.delete(wholeWord = true) })
        type("one ")
        typist.selectWords(1)
        assertTrue(typist.delete())
        assertFalse(typist.delete())
    }

    @Test
    fun `a field that wants keys never says that nothing is left`() {
        start(Field(keysOnly = true, suggests = false))
        assertTrue(List(3) { typist.delete() }.all { it })
        assertEquals(List(3) { KeyEvent.KEYCODE_DEL }, editor.pressed)
    }

    @Test
    fun `a sign ends a word and corrects it too`() {
        type("a teh,")
        has("A the,|")
        type("<")
        has("A teh,|")
    }

    @Test
    fun `without autocorrect nothing changes by itself`() {
        settings = settings.copy(autocorrect = false)
        type("a teh ")
        has("A teh |")
        type("teh")
        assertNull(offer.correction)
        assertEquals(listOf("teh", "the", "tehs"), offer.words)
    }

    @Test
    fun `the bar says what the next space will do, and a tap keeps the word`() {
        type("a teh")
        assertEquals(Offer(listOf("the", "tehs"), typed = "teh", correction = "the", forWord = true), offer)
        typist.choose("teh")
        has("A teh |")
        assertEquals(listOf("teh"), words.sure)
    }

    @Test
    fun `a word from the bar brings its space, which a sign takes back`() {
        type("a teh")
        typist.choose("tehs")
        has("A tehs |")
        type(".")
        has("A tehs. |")
        type("b")
        has("A tehs. [B]|")
    }

    @Test
    fun `a space out of habit after a word from the bar is no second one`() {
        type("a teh")
        typist.choose("the")
        type(" b")
        has("A the [b]|")
    }

    @Test
    fun `two spaces quickly are a full stop`() {
        type("a cat ")
        time += 100
        typist.space()
        has("A cat. |")
        assertEquals(Shift.ON, typist.shift)
        type("b ")
        time += 2000
        typist.space()
        has("A cat. B  |")
    }

    @Test
    fun `a space where the cursor was slid to is no second one`() {
        type("a b ")
        typist.moveCursor(-2)
        typist.cursorDone()
        time += 200
        typist.space()
        has("A  |b ")
    }

    @Test
    fun `no full stop in a password or after another space`() {
        start(Field(kind = FieldKind.PASSWORD, suggests = false, corrects = false, learns = false))
        type("ab ")
        time += 100
        typist.space()
        has("ab  |")
        assertEquals(emptyList<String>(), words.learned)
    }

    @Test
    fun `shift is for one letter, and twice for all`() {
        type("a")
        typist.pressShift()
        type("bc")
        has("[ABc]|")
        time += 1000
        typist.pressShift()
        time += 100
        typist.pressShift()
        type("de")
        has("[ABcDE]|")
        assertEquals(Shift.LOCKED, typist.shift)
        typist.pressShift()
        assertEquals(Shift.OFF, typist.shift)
    }

    @Test
    fun `shift by hand turns off the capital that came by itself`() {
        assertEquals(Shift.ON, typist.shift)
        typist.pressShift()
        type("iphone")
        has("[iphone]|")
    }

    @Test
    fun `going back into a word offers others for it, but never changes it`() {
        type("a teh ")
        editor.start = 2
        editor.end = 2
        editor.moveCursor(3)
        typist.moved()
        has("A [the]| ")
        typist.choose("then")
        has("A then| ")
    }

    @Test
    fun `sliding on space takes up only the word where it ends`() {
        type("a tea on")
        assertTrue(typist.moveCursor(-1))
        has("A tea o|n")
        typist.moveCursor(-2)
        has("A tea| on")
        // Such as an app that reports each step late.
        typist.moved()
        has("A tea| on")
        assertEquals(emptyList<String>(), offer.words)
        typist.cursorDone()
        has("A [tea]| on")
        assertTrue(offer.forWord)
        typist.moveCursor(-5)
        assertFalse(typist.moveCursor(-1))
        typist.cursorDone()
        has("|A tea on")
    }

    @Test
    fun `a finger that rested on space without sliding changes nothing`() {
        type("teh")
        typist.cursorDone()
        type(" ")
        has("The |")
    }

    @Test
    fun `in the middle of a word letters go straight in`() {
        type("abcd")
        editor.moveCursor(-2)
        typist.moved()
        has("Ab|cd")
        type("x")
        has("Abx|cd")
    }

    @Test
    fun `a selection is replaced and deleted as a whole`() {
        type("one two ")
        editor.selectBefore(4)
        typist.moved()
        type("x")
        has("One x|")
        editor.selectBefore(3)
        typist.moved()
        type("<")
        has("[On]|")
    }

    @Test
    fun `an emoji goes away as a whole`() {
        type("a ")
        typist.insert("👨‍👩‍👧")
        typist.insert("👍🏽")
        type("<")
        has("A 👨‍👩‍👧|")
        type("<")
        has("A |")
    }

    @Test
    fun `delete by words, held or by sliding`() {
        type("one two three ")
        typist.delete(wholeWord = true)
        has("One two |")
        typist.selectWords(2)
        has("|One two |")
        typist.deleteSelection()
        has("|")
    }

    @Test
    fun `a drawn word takes its spaces and capital, and goes as a whole`() {
        typist.swipe(FloatArray(4))
        has("[Hello]|")
        assertEquals(listOf("Hello", "Hollow"), offer.words)
        typist.swipe(FloatArray(4))
        has("Hello [hello]|")
        type("<")
        has("Hello |")
        typist.swipe(FloatArray(4))
        typist.choose("hollow")
        has("Hello hollow |")
        typist.swipe(FloatArray(4))
        type(".")
        has("Hello hollow hello.|")
        type("a")
        has("Hello hollow hello.[a]|")
    }

    @Test
    fun `a letter after a drawn word begins a new one`() {
        typist.swipe(FloatArray(4))
        type("a")
        has("Hello [a]|")
    }

    @Test
    fun `a slide with no way to go changes nothing`() {
        typist.swipe(FloatArray(4))
        assertFalse(typist.moveCursor(1))
        typist.cursorDone()
        type("teh")
        has("Hello [teh]|")
        assertFalse(typist.moveCursor(1))
        typist.cursorDone()
        type(" ")
        has("Hello the |")
    }

    @Test
    fun `what is typed while a drawn word is looked up comes after it`() {
        val later = mutableListOf<() -> Unit>()
        words.later = later
        typist.swipe(FloatArray(4))
        type(" a")
        has("|")
        while (later.isNotEmpty()) later.removeAt(0)()
        has("Hello [a]|")
    }

    @Test
    fun `delete says that nothing went while it waits for a drawn word`() {
        val later = mutableListOf<() -> Unit>()
        words.later = later
        typist.swipe(FloatArray(4))
        assertEquals(listOf(false, false), List(2) { typist.delete() })
        type("ab")
        while (later.isNotEmpty()) later.removeAt(0)()
        has("[Ab]|")
        // The first took the word, and the second found nothing.
        assertEquals(listOf(KeyEvent.KEYCODE_DEL), editor.pressed)
        assertEquals(listOf(true, true, false), List(3) { typist.delete() })
    }

    @Test
    fun `an answer for an older word is not shown`() {
        val later = mutableListOf<() -> Unit>()
        words.later = later
        type("a teh")
        val late = later.toList()
        type(" ")
        offer = Offer()
        late.forEach { it() }
        assertEquals(Offer(), offer)
    }

    @Test
    fun `a space before the answer is there waits for the correction`() {
        words.later = mutableListOf()
        type("a teh ")
        has("A the |")
    }

    @Test
    fun `nothing is learned in private`() {
        settings = settings.copy(private = true)
        type("a teh ")
        start(Field(learns = false))
        type("secret ")
        assertEquals(emptyList<String>(), words.learned)
        settings = settings.copy(private = false, learn = false)
        start(Field())
        type("secret ")
        assertEquals(emptyList<String>(), words.learned)
    }

    @Test
    fun `private words are not learned later either, nor as the words before`() {
        settings = settings.copy(private = true)
        type("my secret pas")
        // The service starts again when the settings change.
        settings = settings.copy(private = false)
        start()
        type("sword and that ")
        assertEquals(listOf("and", "that"), words.learned)
        assertEquals(listOf("and that"), words.pairs)
    }

    @Test
    fun `text that was there before is not learned`() {
        editor.commit("Somebody wrote")
        start()
        type(" this. ")
        typist.moveCursor(-2)
        type(" ")
        assertEquals(listOf("this"), words.learned)
        assertEquals(emptyList<String>(), words.pairs)
    }

    @Test
    fun `in private, nothing learned is asked for and nothing forgotten`() {
        type("a")
        assertEquals(true, words.personal)
        settings = settings.copy(private = true)
        type("b")
        assertEquals(false, words.personal)
        typist.forget("word")
        settings = settings.copy(private = false)
        start(Field(private = true))
        type("c")
        assertEquals(false, words.personal)
        typist.forget("word")
        assertEquals(emptyList<String>(), words.forgotten)
    }

    @Test
    fun `another field doesn't wait for a word drawn in the last one`() {
        val later = mutableListOf<() -> Unit>()
        words.later = later
        typist.swipe(FloatArray(4))
        start()
        type("a")
        has("[A]|")
        later.forEach { it() }
        has("[A]|")
    }

    @Test
    fun `sliding from delete counts from where it began`() {
        type("one two three ")
        typist.selectWords(1)
        has("One two |three |")
        typist.selectWords(2)
        has("One |two three |")
        typist.selectWords(1)
        has("One two |three |")
        typist.selectWords(0)
        typist.deleteSelection()
        has("One two three |")
    }

    @Test
    fun `sliding from delete with a selection deletes that`() {
        type("one two three ")
        editor.selectBefore(6)
        typist.moved()
        typist.selectWords(1)
        typist.selectWords(2)
        has("One two |three |")
        typist.deleteSelection()
        has("One two |")
    }

    @Test
    fun `a correction is shown also without suggestions`() {
        settings = settings.copy(suggestions = false)
        type("a cat")
        assertEquals(Offer(), offer)
        type(" teh")
        assertEquals(Offer(listOf("the"), typed = "teh", correction = "the", forWord = true), offer)
        type(" ")
        has("A cat the |")
    }

    @Test
    fun `a slide on delete that is too short for a word leaves the rest alone`() {
        type("cat<")
        typist.deleteSelection()
        type("r")
        has("[Car]|")
    }

    @Test
    fun `new settings in the middle of a word leave what is there`() {
        settings = settings.copy(suggestions = false)
        type("wor")
        start()
        type("d")
        has("Word|")
    }

    @Test
    fun `delete takes back a correction before a new line too`() {
        type("a teh\n")
        has("A the\n|")
        type("<")
        has("A teh\n|")
    }

    @Test
    fun `french signs keep their space`() {
        start(Field(), Locale.FRENCH)
        type("teh")
        typist.choose("bien")
        type("!")
        has("bien !|")
        start(Field(), Locale.ENGLISH)
        typist.choose("well")
        type("!")
        has("bien ! well! |")
    }

    @Test
    fun `enter types a line or does what the app wants`() {
        type("teh\n")
        has("The\n|")
        assertEquals(Shift.ON, typist.shift)
        start(field.copy(enter = Enter.SEND))
        type("teh\n")
        has("The\nTeh|")
        assertEquals(1, editor.actions)
    }

    @Test
    fun `a terminal gets keys`() {
        start(Field(keysOnly = true, suggests = false, corrects = false))
        type("a<\n")
        assertEquals(listOf(android.view.KeyEvent.KEYCODE_DEL, android.view.KeyEvent.KEYCODE_ENTER), editor.pressed)
        assertEquals("a", editor.keyed.toString())
        has("|")
    }

    @Test
    fun `an emoji from the bar goes behind the word`() {
        type("a pizza")
        typist.choose("🍕")
        has("A pizza 🍕 |")
    }

    @Test
    fun `a shortcut becomes its long text, also without autocorrect`() {
        settings = settings.copy(autocorrect = false, shortcuts = mapOf("omw" to "On my way!"))
        type("a omw")
        assertEquals("On my way!", offer.correction)
        type(" ")
        has("A On my way! |")
        assertEquals(listOf("A"), words.learned)
        type("<")
        has("A omw |")
    }

    @Test
    fun `the words before are those of the same sentence`() {
        type("one. two three fo")
        assertEquals(listOf("Two", "three"), words.asked)
    }
}
