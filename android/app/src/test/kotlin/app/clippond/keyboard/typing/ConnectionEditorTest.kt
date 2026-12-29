package app.clippond.keyboard.typing

import android.app.Application
import android.text.InputType
import android.text.Selection
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import androidx.test.core.app.ApplicationProvider.getApplicationContext
import app.clippond.keyboard.settings.KeyboardSettings
import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class ConnectionEditorTest {
    /** A text field that says where its cursor is when it is told to, as the message takes its time. */
    private open class App : BaseInputConnection(View(getApplicationContext<Application>()), true) {
        val keys = mutableListOf<KeyEvent>()
        val start get() = Selection.getSelectionStart(editable)
        val end get() = Selection.getSelectionEnd(editable)

        override fun sendKeyEvent(event: KeyEvent) = keys.add(event)
        override fun toString() = editable.toString()
    }

    /** It takes the letters, but keeps no word apart that is still being typed. */
    private class Simple : App() {
        override fun setComposingText(text: CharSequence, newCursorPosition: Int) = commitText(text, newCursorPosition)
        override fun setComposingRegion(start: Int, end: Int) = true
    }

    /** As a [Simple] one, but it is too busy to answer when the second letter comes. */
    private class Busy : App() {
        override fun setComposingText(text: CharSequence, newCursorPosition: Int) = commitText(text, newCursorPosition)
        override fun getTextBeforeCursor(length: Int, flags: Int) =
            if (length == "a".length + "ab".length) null else super.getTextBeforeCursor(length, flags)
    }

    /** As a [Simple] one, and what it answers is up to the test. */
    private class Moody : App() {
        var answers: (CharSequence?) -> CharSequence? = { it }
        override fun setComposingText(text: CharSequence, newCursorPosition: Int) = commitText(text, newCursorPosition)
        override fun getTextBeforeCursor(length: Int, flags: Int) = answers(super.getTextBeforeCursor(length, flags))
    }

    /** It keeps a word apart while it is typed, but takes none up again, and may not say so. */
    private class TakesNoneUp(private val says: Boolean = false) : App() {
        var answers = true
        override fun setComposingRegion(start: Int, end: Int) = !says
        override fun getTextBeforeCursor(length: Int, flags: Int) =
            if (answers) super.getTextBeforeCursor(length, flags) else null
    }

    private lateinit var app: App
    private val editor = ConnectionEditor { app }
    private val typist = Typist(editor, FakeWords(), { 0 }, { KeyboardSettings() }, {}, {})

    private fun open(app: App, text: String = "", field: Field = Field(), saysCursor: Boolean = true) {
        this.app = app
        app.commitText(text, 1)
        editor.begin(
            EditorInfo().apply {
                initialSelStart = if (saysCursor) app.start else -1
                initialSelEnd = if (saysCursor) app.end else -1
            },
            field,
        )
        typist.start(field, Locale.ENGLISH)
    }

    private fun report(start: Int = app.start, end: Int = app.end) {
        when (editor.cursorMoved(start, end, BaseInputConnection.getComposingSpanEnd(app.editable!!))) {
            Moved.BY_US -> Unit
            Moved.ELSEWHERE -> typist.moved()
            Moved.WORD_LOST -> typist.lostWord()
        }
    }

    private fun type(text: String) = text.forEach {
        if (it == ' ') typist.space() else typist.type(it.toString())
        report()
    }

    @Test
    fun `a word is typed as one and corrected`() {
        open(App())
        type("teh cat")
        assertTrue(typist.isTyping)
        assertEquals("the cat", app.toString())
    }

    @Test
    fun `an app that keeps no word apart gets each letter once`() {
        open(Simple())
        type("one two")
        assertEquals("one two", app.toString())
        typist.delete()
        report()
        type("o")
        assertEquals("one two", app.toString())
    }

    @Test
    fun `nor twice before it has said anything`() {
        open(Simple())
        typist.type("a")
        typist.type("b")
        typist.type("c")
        assertEquals("abc", app.toString())
        open(Simple(), "one cat")
        typist.type("s")
        assertEquals("one cats", app.toString())
        open(Simple(), "one cat")
        typist.choose("dog")
        assertEquals("one dog ", app.toString())
    }

    @Test
    fun `an app that keeps some words apart, or gives no answer, loses nothing`() {
        open(TakesNoneUp(), "one cat")
        typist.type("s")
        assertEquals("one cats", app.toString())
        open(Busy())
        for (letter in "abc") typist.type(letter.toString())
        assertEquals("abc", app.toString())
    }

    @Test
    fun `an app that kept a word apart may still take none up again`() {
        open(TakesNoneUp(says = true))
        type("cat ")
        typist.delete()
        typist.type("s")
        assertEquals("cats", app.toString())

        val silent = TakesNoneUp()
        open(silent)
        type("cat ")
        typist.delete()
        silent.answers = false
        typist.type("s")
        silent.answers = true
        typist.type("x")
        assertEquals("catsx", silent.toString())

        // Its cursor tells as well.
        val telling = TakesNoneUp()
        open(telling)
        type("cat ")
        typist.delete()
        report()
        telling.answers = false
        typist.type("s")
        telling.answers = true
        report()
        assertEquals("cats", telling.toString())
        typist.type("x")
        assertEquals("catsx", telling.toString())
    }

    @Test
    fun `an app that answers too late or too little gets each letter once`() {
        val app = Moody()
        open(app)
        app.answers = { null }
        typist.type("a")
        typist.type("b")
        app.answers = { it }
        typist.space()
        assertEquals("ab ", app.toString())

        // Its cursor tells as well, before the word is finished.
        open(app.apply { editable!!.clear(); answers = { null } })
        typist.type("a")
        typist.type("b")
        app.answers = { it }
        report()
        typist.space()
        assertEquals("ab ", app.toString())

        val brief = Moody()
        open(brief)
        brief.answers = { it?.takeLast(2) }
        typist.type("a")
        typist.type("b")
        brief.answers = { it }
        typist.type("c")
        assertEquals("abc", brief.toString())
    }

    @Test
    fun `an app that doesn't say where its cursor is loses nothing`() {
        open(App(), "hello world", saysCursor = false)
        assertFalse(typist.isTyping)
        typist.selectWords(1)
        typist.deleteSelection()
        assertEquals("hello world", app.toString())
        typist.type(" ")
        typist.type("a")
        typist.type("b")
        assertEquals("hello world ab", app.toString())
        // Now it does.
        report()
        type("c")
        assertEquals("hello world abc", app.toString())
        assertTrue(typist.isTyping)
    }

    @Test
    fun `late news of a sliding finger's own steps changes nothing`() {
        open(App(), "one two three")
        typist.selectWords(1)
        typist.selectWords(2)
        report(8, 13)
        typist.selectWords(3)
        report(4, 13)
        report(0, 13)
        typist.selectWords(2)
        typist.deleteSelection()
        assertEquals("one ", app.toString())

        typist.moveCursor(-1)
        typist.moveCursor(-1)
        report(3, 3)
        typist.moveCursor(-1)
        assertEquals(1, app.start)
    }

    @Test
    fun `sliding from selected text lets go of it, also at the ends of the text`() {
        for ((steps, expected) in listOf(-1 to "xone two", 1 to "one twox")) {
            val app = App()
            open(app, "one two")
            editor.selectBefore(7)
            assertTrue(typist.moveCursor(steps))
            assertFalse(typist.moveCursor(steps))
            typist.cursorDone()
            typist.type("x")
            assertEquals(expected, app.toString())
        }
    }

    @Test
    fun `sliding goes on from the edges of what was selected backwards`() {
        for ((steps, expected) in listOf(-1 to 1, 1 to 6)) {
            open(App(), "abcdefg")
            app.setSelection(5, 2)
            editor.cursorMoved(app.start, app.end, -1)
            typist.moveCursor(steps)
            assertEquals(expected, app.start)
            assertEquals(expected, app.end)
        }
    }

    @Test
    fun `sliding never ends inside of a character`() {
        val family = "\uD83D\uDC68\uD83C\uDFFD\u200D\uD83D\uDC69\uD83C\uDFFD\u200D\uD83D\uDC67\uD83C\uDFFD\u200D\uD83D\uDC66\uD83C\uDFFD"
        for (character in listOf(family, "a" + "\u0301".repeat(16))) {
            open(App(), "x${character}y")
            typist.moveCursor(-2)
            assertEquals(1, app.start)
            typist.moveCursor(1)
            assertEquals(1 + character.length, app.start)
        }
    }

    @Test
    fun `sliding goes by the text as it is once the word is finished`() {
        val app = Moody()
        open(app, "\uD83D\uDC4D ")
        // Too busy to answer. So the word is there twice until it is finished.
        app.answers = { null }
        typist.type("a")
        typist.type("b")
        app.answers = { it }
        assertNotEquals("\uD83D\uDC4D ab", app.toString())
        typist.moveCursor(-4)
        assertEquals("\uD83D\uDC4D ab", app.toString())
        assertEquals(0, app.start)
    }

    @Test
    fun `an app that refuses keeps the cursor where it was`() {
        val stubborn = object : App() {
            var refuses = true
            override fun setSelection(start: Int, end: Int) = !refuses && super.setSelection(start, end)
        }
        open(stubborn, "one")
        assertFalse(typist.moveCursor(-2))
        stubborn.refuses = false
        assertTrue(typist.moveCursor(-1))
        assertEquals(2, app.start)
    }

    @Test
    fun `a terminal gets arrow keys`() {
        open(App(), field = Field(keysOnly = true, suggests = false))
        typist.moveCursor(-2)
        typist.moveCursor(1)
        val pressed = app.keys.filter { it.action == KeyEvent.ACTION_DOWN }.map { it.keyCode }
        assertEquals(listOf(KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT), pressed)
    }

    @Test
    fun `only an app that tells can say that nothing is left to delete`() {
        open(App(), "ab ")
        assertEquals(listOf(true, true, true, false, false), List(5) { typist.delete().also { report() } })

        // Too busy to answer
        val app = Moody()
        open(app)
        app.answers = { null }
        assertTrue(typist.delete())
        app.answers = { it }
        assertFalse(typist.delete())

        open(App(), saysCursor = false)
        assertTrue(typist.delete())

        // A game that takes the letters and keeps none of them in its field
        val game = Moody()
        open(game, field = Field(suggests = false))
        game.answers = { "" }
        typist.type("a")
        assertTrue(typist.delete())
        assertEquals(KeyEvent.KEYCODE_DEL, game.keys.last().keyCode)
    }

    @Test
    fun `half an emoji is none`() {
        open(App(), "👋x👋")
        assertEquals("", editor.before(1))
        assertEquals("x👋", editor.before(4))
        app.setSelection(0, 0)
        assertEquals("👋x", editor.after(4))
    }

    @Test
    fun `a terminal gets a key for each letter`() {
        val field = Field.of(EditorInfo().apply { inputType = InputType.TYPE_NULL })
        // Nor words drawn over the keys.
        assertFalse(field.suggests)
        open(App(), field = field)
        type("l s")
        val down = app.keys.filter { it.action == KeyEvent.ACTION_DOWN }.map { it.keyCode }
        assertEquals(listOf(KeyEvent.KEYCODE_L, KeyEvent.KEYCODE_SPACE, KeyEvent.KEYCODE_S), down)
        assertEquals("", app.toString())
    }
}
