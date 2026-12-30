package app.clippond.keyboard.typing

import android.icu.text.BreakIterator
import android.os.SystemClock
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import kotlin.math.abs

/** What a report of the app about its cursor means. */
enum class Moved {
    /** It is where we put it. */
    BY_US,
    /** Somebody else moved it, or changed the text. */
    ELSEWHERE,
    /** The app doesn't keep the word that is being typed apart, and would add it again at the next letter. */
    WORD_LOST,
}

/**
 * Edits the text of the app through Android. The app tells where its cursor is only
 * later, so this keeps count itself, to know its own changes from somebody else's.
 */
class ConnectionEditor(private val connection: () -> InputConnection?) : Editor {
    private data class Range(val start: Int, val end: Int)

    private var field = Field()
    private var info = EditorInfo()

    /** What is selected, or null as long as the app doesn't say. */
    private var selected: Range? = null
    /** The word that is being typed, which ends at the cursor. */
    private var word = ""
    /** The app showed that it keeps that word apart. */
    private var keepsWords = false
    /** What stands before the cursor in an app that doesn't. */
    private var pieces = ""
    /** The first of them, if it was there before and the app was asked to take it up again. */
    private var takenUp = ""
    /** What our own changes select, until the app has said so. */
    private val expected = ArrayDeque<Range>()

    fun begin(info: EditorInfo, field: Field) {
        this.info = info
        this.field = field
        val (a, b) = info.initialSelStart to info.initialSelEnd
        selected = if (a >= 0 && b >= 0) Range(minOf(a, b), maxOf(a, b)) else null
        word = ""
        pieces = ""
        takenUp = ""
        keepsWords = false
        expected.clear()
    }

    /** `composingEnd` is where the app ends the word that is being typed, or -1. */
    fun cursorMoved(newStart: Int, newEnd: Int, composingEnd: Int): Moved {
        // Some apps name the end first if it was selected backwards.
        val new = Range(minOf(newStart, newEnd), maxOf(newStart, newEnd))
        val isExpected = new in expected || new == selected && expected.isEmpty()
        if (!isExpected && isBehindPieces(new) && addsWords(word)) {
            putRight(word)
            word = ""
            return Moved.WORD_LOST
        }
        val atWord = word.isNotEmpty() && newStart == newEnd && newEnd == composingEnd
        if (!isExpected && !atWord) {
            expected.clear()
            selected = new
            word = ""
            return Moved.ELSEWHERE
        }
        while (expected.isNotEmpty() && expected.removeFirst() != new) Unit
        if (expected.isNotEmpty()) return Moved.BY_US
        selected = new
        if (composingEnd >= 0 && isExpected) keepsWords = true
        if (word.isEmpty() || composingEnd >= 0) return Moved.BY_US
        word = ""
        return Moved.WORD_LOST
    }

    /** Where the cursor is if the app has added each piece behind the last, or the newest behind what it didn't take up. */
    private fun isBehindPieces(at: Range) =
        !keepsWords && word.isNotEmpty() && selected != null && at.start == at.end &&
            (at.end == from + pieces.length || takenUp.isNotEmpty() && at.end == from + takenUp.length + word.length)

    private fun expect(start: Int, end: Int = start) {
        // Without a place to count from, only the app can tell.
        if (selected == null) return
        val new = Range(start.coerceAtLeast(0), end.coerceAtLeast(0))
        selected = new
        if (expected.size > 64) expected.removeFirst()
        expected.addLast(new)
    }

    /** Where the word that is being typed begins, or else what is selected. */
    private val from get() = (selected?.start ?: 0) - word.length

    override fun beforeOrNull(length: Int): String? {
        val text = connection()?.getTextBeforeCursor(length, 0)?.toString() ?: return null
        // The app may have cut a character in two.
        return if (text.firstOrNull()?.isLowSurrogate() == true) text.drop(1) else text
    }

    override fun after(length: Int): String {
        val text = connection()?.getTextAfterCursor(length, 0)?.toString().orEmpty()
        return if (text.lastOrNull()?.isHighSurrogate() == true) text.dropLast(1) else text
    }

    override val hasSelection get() = selected?.let { it.start != it.end } == true
    override val knowsCursor get() = selected != null
    override val isAtStart get() = selected == Range(0, 0)

    override fun compose(text: String): Boolean {
        connection()?.setComposingText(text, 1)
        if (word.isEmpty()) startPieces("")
        val kept = isReplaced(text)
        expect(from + text.length)
        word = if (kept) text else ""
        return kept
    }

    override fun commit(text: String) {
        connection()?.commitText(text, 1)
        if (word.isNotEmpty()) isReplaced(text)
        expect(from + text.length)
        word = ""
    }

    /**
     * Some apps take the word that is being typed as finished, and then have the new one
     * behind it. Asking takes time, so only until the app has shown that it isn't one of them.
     */
    private fun isReplaced(new: String): Boolean {
        if (keepsWords) return true
        val twice = pieces.isNotEmpty()
        pieces += new
        // The first one is the same in every app.
        if (!twice || !addsWords(new)) return true
        putRight(new)
        return false
    }

    /** Whether what stands before the cursor is each of the pieces, one behind the other. */
    private fun addsWords(newest: String): Boolean {
        val left = connection()?.getTextBeforeCursor(pieces.length, 0)?.toString() ?: return false
        if (left == pieces) return true
        // It took nothing up again, but has replaced what came after that.
        if (takenUp.isNotEmpty() && left.endsWith(takenUp + newest)) {
            pieces = takenUp + newest
            return true
        }
        // An answer that is shorter than asked for may have been cut, and proves nothing.
        if (left.length >= pieces.length && left.endsWith(newest)) keepsWords = true
        return false
    }

    private fun startPieces(first: String) {
        pieces = first
        takenUp = first
    }

    private fun putRight(word: String) = together {
        // Android leaves out the word that is being typed when it deletes.
        connection()?.finishComposingText()
        connection()?.deleteSurroundingText(pieces.length, 0)
        connection()?.commitText(word, 1)
    }

    override fun finishComposing() {
        // The app may not have answered while the word was typed, and this is the last chance to ask.
        if (!keepsWords && word.isNotEmpty() && pieces.length > word.length && addsWords(word)) putRight(word)
        connection()?.finishComposingText()
        word = ""
        selected?.let { expect(it.start, it.end) }
    }

    override fun composeBefore(word: String): Boolean {
        val cursor = selected?.start ?: return false
        if (connection()?.setComposingRegion((cursor - word.length).coerceAtLeast(0), cursor) != true) return false
        this.word = word
        startPieces(word)
        // Some apps keep a new word apart but take none up again, and few of them say so.
        keepsWords = false
        expect(cursor)
        return true
    }

    override fun deleteBefore(length: Int) {
        connection()?.deleteSurroundingText(length, 0)
        selected?.let { expect(it.start - length) }
    }

    override fun selectBefore(length: Int) {
        val end = selected?.end ?: return
        val start = (end - length).coerceAtLeast(0)
        connection()?.setSelection(start, end)
        expect(start, end)
    }

    override fun canMove(steps: Int): Boolean {
        val now = selected
        // At the end of the text a selection still goes, or the next letter would replace it.
        return field.keysOnly || now == null || now.start != now.end || distance(steps) != 0
    }

    override fun moveCursor(steps: Int): Boolean {
        val now = selected
        if (field.keysOnly || now == null) {
            repeat(abs(steps)) {
                press(if (steps < 0) KeyEvent.KEYCODE_DPAD_LEFT else KeyEvent.KEYCODE_DPAD_RIGHT)
            }
            return true
        }
        val distance = distance(steps)
        if (distance == 0 && now.start == now.end) return false
        val to = (if (steps < 0) now.start else now.end) + distance
        if (connection()?.setSelection(to, to) != true) return false
        expect(to)
        return true
    }

    /** How far so many characters reach, as far as there are any. */
    private fun distance(steps: Int): Int {
        val left = steps < 0
        val text = if (left) before(-steps * LONGEST) else after(steps * LONGEST)
        val characters = BreakIterator.getCharacterInstance()
        characters.setText(text)
        var at = if (left) characters.last() else characters.first()
        repeat(abs(steps)) {
            val next = if (left) characters.previous() else characters.next()
            if (next != BreakIterator.DONE) at = next
        }
        return if (left) at - text.length else at
    }

    override fun pressFor(text: String) {
        val keys = KeyCharacterMap.load(KeyCharacterMap.VIRTUAL_KEYBOARD).getEvents(text.toCharArray())
        // No key types an emoji, for example.
        if (keys == null) connection()?.commitText(text, 1) else keys.forEach { connection()?.sendKeyEvent(it) }
    }

    override fun press(keyCode: Int) = press(keyCode, 0)

    fun press(keyCode: Int, meta: Int) {
        // Android's text fields go by the shift key itself when they select.
        val shift = meta and KeyEvent.META_SHIFT_ON != 0
        if (shift) send(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_SHIFT_LEFT, meta)
        send(KeyEvent.ACTION_DOWN, keyCode, meta)
        send(KeyEvent.ACTION_UP, keyCode, meta)
        if (shift) send(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_SHIFT_LEFT, 0)
    }

    private fun send(action: Int, keyCode: Int, meta: Int) {
        val time = SystemClock.uptimeMillis()
        val flags = KeyEvent.FLAG_SOFT_KEYBOARD or KeyEvent.FLAG_KEEP_TOUCH_MODE
        connection()?.sendKeyEvent(
            KeyEvent(time, time, action, keyCode, 0, meta, KeyCharacterMap.VIRTUAL_KEYBOARD, 0, flags),
        )
    }

    override fun enterAction() {
        val id = info.actionId.takeIf { info.actionLabel != null && it != 0 }
        connection()?.performEditorAction(id ?: (info.imeOptions and EditorInfo.IME_MASK_ACTION))
    }

    override fun wantsCapital() = connection()?.getCursorCapsMode(field.inputType)?.let { it != 0 } == true

    override fun together(what: () -> Unit) {
        val connection = connection()
        connection?.beginBatchEdit()
        try {
            what()
        } finally {
            connection?.endBatchEdit()
        }
    }

    private companion object {
        /** More characters than one that a reader sees is ever made of. */
        const val LONGEST = 64
    }
}
