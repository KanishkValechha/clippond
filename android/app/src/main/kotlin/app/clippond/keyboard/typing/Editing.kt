package app.clippond.keyboard.typing

import android.view.KeyEvent
import android.view.inputmethod.InputConnection
import app.clippond.keyboard.keys.EditKey

/** Moves the cursor, selects, copies and undoes, for the page with the arrows. */
class Editing(private val editor: ConnectionEditor, private val connection: () -> InputConnection?) {
    /** While this is on, the arrows select. */
    var selecting = false

    fun press(key: EditKey) {
        when (key) {
            EditKey.LEFT -> arrow(KeyEvent.KEYCODE_DPAD_LEFT)
            EditKey.RIGHT -> arrow(KeyEvent.KEYCODE_DPAD_RIGHT)
            EditKey.UP -> arrow(KeyEvent.KEYCODE_DPAD_UP)
            EditKey.DOWN -> arrow(KeyEvent.KEYCODE_DPAD_DOWN)
            EditKey.START -> arrow(KeyEvent.KEYCODE_MOVE_HOME)
            EditKey.END -> arrow(KeyEvent.KEYCODE_MOVE_END)
            EditKey.SELECT -> selecting = !selecting
            EditKey.SELECT_ALL -> connection()?.performContextMenuAction(android.R.id.selectAll)
            EditKey.CUT -> done(android.R.id.cut)
            EditKey.COPY -> done(android.R.id.copy)
            EditKey.PASTE -> done(android.R.id.paste)
            EditKey.UNDO -> editor.press(KeyEvent.KEYCODE_Z, CTRL)
            EditKey.REDO -> editor.press(KeyEvent.KEYCODE_Z, CTRL or SHIFT)
        }
    }

    private fun arrow(keyCode: Int) = editor.press(keyCode, if (selecting) SHIFT else 0)

    private fun done(action: Int) {
        connection()?.performContextMenuAction(action)
        selecting = false
    }

    private companion object {
        const val SHIFT = KeyEvent.META_SHIFT_ON or KeyEvent.META_SHIFT_LEFT_ON
        const val CTRL = KeyEvent.META_CTRL_ON or KeyEvent.META_CTRL_LEFT_ON
    }
}
