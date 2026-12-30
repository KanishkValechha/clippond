package app.clippond.keyboard

import app.clippond.keyboard.keys.EditKey
import app.clippond.keyboard.keys.KeyTarget
import app.clippond.keyboard.keys.Language
import app.clippond.keyboard.panel.PanelSearch
import app.clippond.keyboard.typing.Editing
import app.clippond.keyboard.typing.Typist

/** Passes on what the keys ask for: to the text of the app, or to the search of a panel while that is open. */
class KeyCommands(
    private val typist: Typist,
    private val editing: Editing,
    private val search: PanelSearch,
    private val more: More,
) : KeyTarget {
    /** What concerns the whole keyboard. */
    interface More {
        fun openEmoji()
        fun use(language: Language)
        fun chooseKeyboard()
        /** False in a password field, once the user was told so. */
        fun mayCopy(): Boolean
    }

    override fun type(text: String, x: Float, y: Float) {
        if (search.active) search.text += text else typist.type(text, x, y)
    }

    override fun space() {
        if (search.active) search.text += " " else typist.space()
    }

    /** A search shows what it finds at once, so there is nothing to do for enter. */
    override fun enter() {
        if (!search.active) typist.enter()
    }

    override fun delete(wholeWord: Boolean): Boolean {
        if (!search.active) return typist.delete(wholeWord)
        val deleted = search.text.isNotEmpty()
        search.text = search.text.dropLast(1)
        return deleted
    }

    override fun selectWords(count: Int) {
        if (!search.active) typist.selectWords(count)
    }

    override fun deleteSelection() {
        if (search.active) search.text = "" else typist.deleteSelection()
    }

    override fun moveCursor(steps: Int) = !search.active && typist.moveCursor(steps)

    override fun cursorDone() {
        if (!search.active) typist.cursorDone()
    }

    override fun pressShift() {
        if (!search.active) typist.pressShift()
    }

    override fun releaseShift() = typist.releaseShift()

    override fun swipe(path: FloatArray) = typist.swipe(path)

    override fun edit(how: EditKey) {
        typist.stop()
        // The app would hand out dots, and the last letter as long as that can be seen.
        if ((how == EditKey.COPY || how == EditKey.CUT) && !more.mayCopy()) return
        editing.press(how)
    }

    override fun openEmoji() = more.openEmoji()
    override fun use(language: Language) = more.use(language)
    override fun chooseKeyboard() = more.chooseKeyboard()
    override val selecting get() = editing.selecting
}
