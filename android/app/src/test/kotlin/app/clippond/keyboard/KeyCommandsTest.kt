package app.clippond.keyboard

import app.clippond.keyboard.keys.Language
import app.clippond.keyboard.panel.PanelSearch
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.typing.ConnectionEditor
import app.clippond.keyboard.typing.Editing
import app.clippond.keyboard.typing.FakeEditor
import app.clippond.keyboard.typing.FakeWords
import app.clippond.keyboard.typing.Typist
import org.junit.Assert.assertEquals
import org.junit.Test

class KeyCommandsTest {
    private val editor = FakeEditor()
    private val search = PanelSearch()
    private val more = object : KeyCommands.More {
        override fun openEmoji() = Unit
        override fun use(language: Language) = Unit
        override fun chooseKeyboard() = Unit
        override fun mayCopy() = true
    }
    private val commands = KeyCommands(
        Typist(editor, FakeWords(), { 0 }, { KeyboardSettings() }, {}, {}),
        Editing(ConnectionEditor { null }) { null },
        search,
        more,
    )

    @Test
    fun `delete in a search says when nothing is left there, and leaves the app alone`() {
        editor.commit("text of the app")
        search.start()
        search.text = "ab"
        assertEquals(listOf(true, true, false), List(3) { commands.delete(wholeWord = false) })
        assertEquals("", search.text)
        assertEquals("text of the app", editor.text.toString())
    }
}
