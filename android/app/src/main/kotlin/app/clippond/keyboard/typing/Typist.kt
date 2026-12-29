package app.clippond.keyboard.typing

import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.words.Suggestions
import app.clippond.keyboard.words.Touch
import java.util.Locale

enum class Shift { OFF, ON, LOCKED }

/** What the bar above the keys offers. */
data class Offer(
    val words: List<String> = emptyList(),
    /** What was typed, if the next space would change it. A tap keeps it. */
    val typed: String? = null,
    /** The one that the next space puts in its place. */
    val correction: String? = null,
    /** They are for a word that is there already, and not guesses at the next one. */
    val forWord: Boolean = false,
)

/**
 * Turns keys into text. It keeps the word that is being typed as the field's composing
 * text, so that a suggestion can replace it, and everything else goes straight in.
 */
class Typist(
    private val editor: Editor,
    private val words: Words,
    private val now: () -> Long,
    private val settings: () -> KeyboardSettings,
    private val onOffer: (Offer) -> Unit,
    private val onShift: (Shift) -> Unit,
) {
    private var field = Field()
    private var locale = Locale.ENGLISH
    private val isPrivate get() = field.private || settings().private
    private val learning = Learning(words) { field.learns && settings().learn && !isPrivate }

    private val typed = StringBuilder()
    private val touches = ArrayList<Touch>()
    /** The words before the one that is being typed. */
    private var before = emptyList<String>()
    /** It came from a line drawn over the keys. */
    private var swiped = false
    /** What it was when the cursor came back to it. Then it is what the user wants. */
    private var resumed: String? = null
    /** It was typed here, and all of it while learning was allowed. */
    private var mayLearn = false
    private var answer: Suggestions? = null
    /** Counts what was typed, so that a late answer is not shown for something else. */
    private var turn = 0

    /** What delete brings back right after a correction. */
    private class Undo(val typed: String, val corrected: String, val sign: String, val mayLearn: Boolean)
    private var undo: Undo? = null

    /** The space before the cursor came from us, so that a full stop may take its place. */
    private var ownSpace = false
    private var lastSpace = Long.MIN_VALUE / 2
    private var lastShift = Long.MIN_VALUE / 2

    /** What was before the cursor when a finger began to slide from delete. */
    private var slidFrom: String? = null

    /** A finger is moving the cursor. What it passes on the way doesn't matter. */
    private var sliding = false

    /** A drawn word is being looked up, and what is typed meanwhile waits for it. */
    private var waiting: ArrayDeque<() -> Unit>? = null

    var shift = Shift.OFF
        private set(value) {
            if (field != value) {
                field = value
                onShift(value)
            }
        }

    /** False if the app doesn't keep the word that is being typed apart. Then letters go straight in. */
    private var keepsWords = true

    val isTyping get() = typed.isNotEmpty()

    /** The word that is being typed, as far as it goes. */
    val word get() = typed.toString()

    fun start(field: Field, locale: Locale) {
        // The same field may go on with other settings, and what is there must stay.
        if (isTyping) editor.finishComposing()
        this.field = field
        this.locale = locale
        shift = Shift.OFF
        waiting = null
        sliding = false
        keepsWords = true
        learning.start()
        reset()
        settle()
    }

    fun use(locale: Locale) {
        this.locale = locale
    }

    /** What is there stays, and nothing more is done to it. */
    fun stop() {
        waiting = null
        sliding = false
        if (isTyping) editor.finishComposing()
        reset()
        offer(Offer())
    }

    /** The app took the word as finished, and would add it a second time with the next letter. */
    fun lostWord() {
        keepsWords = false
        stop()
    }

    /** Somebody else moved the cursor or changed the text. */
    fun moved() {
        waiting = null
        if (isTyping) editor.finishComposing()
        reset()
        if (!sliding) settle()
    }

    // Keys

    fun type(text: String, x: Float = Float.NaN, y: Float = Float.NaN): Unit = inTurn {
        val capital = shift != Shift.OFF
        val shown = if (capital && text.length <= 2) text.uppercase(locale) else text
        when {
            field.keysOnly -> editor.pressFor(shown)
            !continuesWord(shown) -> sign(shown)
            else -> letter(shown, x, y)
        }
        if (shift == Shift.ON) shift = Shift.OFF
        if (!isTyping) capitalIfNeeded()
    }

    private fun continuesWord(text: String): Boolean {
        val c = text.codePointAt(0)
        if (text.length > Character.charCount(c)) return false
        // In a word they are part of it, such as in "don't" and "h2o".
        return Character.isLetter(c) || isTyping && !swiped && (Character.isDigit(c) || c == '\''.code || c == '’'.code) ||
            Character.getType(c) == Character.NON_SPACING_MARK.toInt() || Character.getType(c) == Character.COMBINING_SPACING_MARK.toInt()
    }

    private fun letter(text: String, x: Float, y: Float) = editor.together {
        undo = null
        if (swiped) {
            endWord()
            editor.commit(" ")
        }
        if (!isTyping && (editor.hasSelection || !startsWord())) {
            editor.commit(text)
            return@together
        }
        if (!isTyping) {
            before = context()
            mayLearn = learning.isAllowed
        }
        ownSpace = false
        typed.append(text)
        touches += Touch(text.codePointAt(0), x, y)
        compose(typed.toString())
        look()
    }

    private fun compose(text: String) {
        if (!editor.compose(text)) lostWord()
    }

    /** In the middle of a word, suggestions would know only a part of it. */
    private fun startsWord(): Boolean {
        if (!field.suggests || !keepsWords) return false
        val left = editor.before(2)
        return !(left.isNotEmpty() && Character.isLetterOrDigit(left.codePointBefore(left.length))) &&
            !(editor.after(1).firstOrNull()?.isLetter() ?: false)
    }

    private fun sign(text: String) = editor.together {
        val hugs = text.length == 1 && text[0] in HUGS_WORD
        val replacesSpace = hugs && ownSpace && !(locale.language == "fr" && text[0] in FRENCH_AFTER_SPACE)
        endWord(text)
        if (replacesSpace && editor.before(1) == " ") {
            editor.deleteBefore(1)
            editor.commit("$text ")
        } else {
            editor.commit(text)
            ownSpace = false
        }
        look()
    }

    fun space(): Unit = inTurn {
        val time = now()
        val twice = time - lastSpace < DOUBLE_MS
        editor.together {
            when {
                field.keysOnly -> editor.pressFor(" ")
                isTyping -> {
                    endWord(" ")
                    editor.commit(" ")
                }
                // They picked a word, which brought its space, and typed one out of habit.
                ownSpace && editor.before(1) == " " -> Unit
                twice && settings().doubleSpace && field.isProse && endsWithWordAndSpace(editor.before(3)) -> {
                    editor.deleteBefore(1)
                    editor.commit(". ")
                    undo = null
                }
                else -> {
                    undo = null
                    editor.commit(" ")
                }
            }
        }
        ownSpace = false
        lastSpace = if (twice) Long.MIN_VALUE / 2 else time
        capitalIfNeeded()
        look()
    }

    fun enter(): Unit = inTurn {
        editor.together {
            if (field.enter == Enter.NEW_LINE) endWord("\n") else endWord().also { undo = null }
            ownSpace = false
            when {
                field.keysOnly -> editor.press(android.view.KeyEvent.KEYCODE_ENTER)
                field.enter == Enter.NEW_LINE -> editor.commit("\n")
                else -> editor.enterAction()
            }
        }
        capitalIfNeeded()
        look()
    }

    /**
     * False if nothing was deleted, or not yet, as it waits for a drawn word. True as well
     * where the app doesn't let us know.
     */
    fun delete(wholeWord: Boolean = false): Boolean {
        var deleted = false
        inTurn { deleted = deleteNow(wholeWord) }
        return deleted
    }

    private fun deleteNow(wholeWord: Boolean): Boolean {
        var nothingLeft = false
        ownSpace = false
        lastSpace = Long.MIN_VALUE / 2
        val back = undo
        undo = null
        when {
            field.keysOnly -> editor.press(android.view.KeyEvent.KEYCODE_DEL)
            isTyping && (swiped || wholeWord) -> {
                editor.commit("")
                reset()
                settle()
            }
            isTyping -> {
                typed.setLength(startOfLastCharacter(typed.toString(), locale))
                while (touches.size > typed.codePointCount(0, typed.length)) touches.removeAt(touches.lastIndex)
                compose(typed.toString())
                if (!isTyping) {
                    reset()
                    settle()
                } else look()
            }
            editor.hasSelection -> editor.commit("").also { settle() }
            back != null && editor.before(back.corrected.length + back.sign.length) == back.corrected + back.sign ->
                bringBack(back)
            else -> {
                val answer = editor.beforeOrNull(if (wholeWord) LONG else LONGEST_CHARACTER)
                val left = answer.orEmpty()
                // An app that keeps its text to itself says the same, but its cursor is seldom at the start.
                nothingLeft = answer == "" && editor.isAtStart
                val from = if (wholeWord) lengthOfWords(left, 1) else left.length - startOfLastCharacter(left, locale)
                // Even then the app may do something, such as removing a bullet.
                if (from > 0) editor.deleteBefore(from) else editor.press(android.view.KeyEvent.KEYCODE_DEL)
                resume()
            }
        }
        if (!isTyping) capitalIfNeeded()
        return !nothingLeft
    }

    /** They want what they typed, and not our word for it. */
    private fun bringBack(back: Undo) = editor.together {
        editor.deleteBefore(back.corrected.length + back.sign.length)
        editor.commit(back.typed + back.sign)
        if (back.mayLearn) learning.learn(back.typed, context().dropLast(1), sure = true)
        offer(Offer(words = listOf(back.typed, back.corrected), forWord = true))
    }

    /** For a finger that slides from delete to the left. What is selected already just goes when it lifts. */
    fun selectWords(count: Int): Unit = inTurn {
        if (isTyping) editor.finishComposing().also { reset() }
        if (slidFrom == null && !editor.hasSelection) slidFrom = editor.before(LONG)
        slidFrom?.let { editor.selectBefore(lengthOfWords(it, count)) }
    }

    /** For a finger that slides on the space bar. False if the cursor was at the end already. */
    fun moveCursor(steps: Int): Boolean {
        var moved = false
        inTurn {
            if (!sliding) {
                if (!editor.canMove(steps)) return@inTurn
                if (isTyping) editor.finishComposing()
                reset()
                offer(Offer())
                sliding = true
                // The next space is somewhere else, and no second one.
                lastSpace = Long.MIN_VALUE / 2
            }
            moved = editor.moveCursor(steps)
        }
        return moved
    }

    fun cursorDone(): Unit = inTurn {
        // It may have rested there, or there was no way to go. Then the word goes on.
        if (!sliding) return@inTurn
        sliding = false
        settle()
    }

    fun deleteSelection(): Unit = inTurn {
        slidFrom = null
        // It didn't slide as far as a word, and what delete left of this one is still being typed.
        if (isTyping) return@inTurn
        if (editor.hasSelection) editor.commit("")
        settle()
    }

    // Shift

    /** Again and quickly, it stays on. */
    fun pressShift() {
        val time = now()
        val twice = time - lastShift < DOUBLE_SHIFT_MS
        lastShift = time
        shift = when {
            shift == Shift.LOCKED -> Shift.OFF
            twice -> Shift.LOCKED
            shift == Shift.ON -> Shift.OFF
            else -> Shift.ON
        }
    }

    fun lockShift() {
        shift = Shift.LOCKED
    }

    /** It was held while something else was typed. */
    fun releaseShift() {
        shift = Shift.OFF
        lastShift = Long.MIN_VALUE / 2
    }

    // Words

    fun swipe(path: FloatArray): Unit = inTurn {
        editor.together {
            if (isTyping) {
                endWord()
                editor.commit(" ")
            } else if (needsSpaceBeforeWord(editor.before(1))) {
                editor.commit(" ")
            }
        }
        before = context()
        val queue = ArrayDeque<() -> Unit>()
        waiting = queue
        words.swipe(path, before, personal = !isPrivate) { found ->
            if (waiting === queue) {
                waiting = null
                if (found.isNotEmpty()) take(found)
                while (queue.isNotEmpty() && waiting == null) queue.removeFirst()()
                waiting?.addAll(queue)
            }
        }
    }

    private fun take(found: List<String>) {
        val cased = found.map(::inCase)
        undo = null
        ownSpace = false
        typed.append(cased[0])
        swiped = true
        mayLearn = learning.isAllowed
        compose(cased[0])
        if (isTyping) offer(Offer(words = cased.take(4), forWord = true))
        if (shift == Shift.ON) shift = Shift.OFF
    }

    private fun inCase(word: String) = when (shift) {
        Shift.OFF -> word
        Shift.ON -> word.replaceFirstChar { it.titlecase(locale) }
        Shift.LOCKED -> word.uppercase(locale)
    }

    /** The user picked one from the bar. */
    fun choose(word: String): Unit = inTurn {
        val wasTyped = isTyping
        val isWord = word.any(Char::isLetter)
        editor.together {
            when {
                // A picture goes behind the word, and doesn't replace it.
                !isWord && wasTyped -> {
                    endWord()
                    editor.commit(" $word")
                }
                else -> {
                    if (!wasTyped && needsSpaceBeforeWord(editor.before(1))) editor.commit(" ")
                    val told = if (wasTyped) before else context()
                    // They keep a word that we would have changed.
                    val insisted = answer?.correction != null && word == typed.toString()
                    editor.commit(word)
                    if (isWord && (!wasTyped || mayLearn) && word != resumed) learning.learn(word, told, insisted)
                    reset()
                }
            }
            undo = null
            if (settings().spaceAfterWord && !editor.after(1).startsWith(' ')) {
                editor.commit(" ")
                ownSpace = true
            }
        }
        if (shift == Shift.ON) shift = Shift.OFF
        capitalIfNeeded()
        look()
    }

    /** To forget one, it has to be written down. */
    fun forget(word: String) {
        if (!isPrivate) words.forget(word)
        look()
    }

    /** Text that comes as it is: an emoji, or something from the clipboard. */
    fun insert(text: String, commit: (String) -> Unit = editor::commit): Unit = inTurn {
        endWord()
        undo = null
        ownSpace = false
        commit(text)
        capitalIfNeeded()
        look()
    }

    /** Leaves the word and, if `sign` ends it, puts the correction in its place. */
    private fun endWord(sign: String? = null) {
        if (!isTyping) {
            undo = null
            return
        }
        val word = typed.toString()
        val long = if (sign != null) shortcut() else null
        val corrected = long ?: if (sign != null && mayCorrect()) correctionNow() else null
        if (corrected != null && corrected != word) {
            editor.commit(corrected)
            undo = Undo(word, corrected, sign.orEmpty(), mayLearn)
        } else {
            editor.finishComposing()
            undo = null
        }
        val result = corrected ?: word
        if (long == null && mayLearn && result != resumed) learning.learn(result, before)
        val kept = undo
        reset()
        undo = kept
    }

    private fun mayCorrect() = settings().autocorrect && field.corrects && !swiped && resumed == null

    /** The long text that the user wants for what they typed. */
    private fun shortcut() = settings().shortcuts[typed.toString().lowercase()]?.takeIf { !swiped && resumed == null }

    private fun correctionNow() = (answer ?: words.suggestNow(touches, before, personal = !isPrivate)).correction

    /** Asks for words that fit what is there now. */
    private fun look() {
        turn++
        answer = null
        if (!field.suggests) return offer(Offer())
        val asked = turn
        when {
            swiped -> Unit
            isTyping -> words.suggest(touches.toList(), before, personal = !isPrivate) { found ->
                if (asked == turn) {
                    answer = found
                    show(found)
                }
            }
            // In an empty field, nothing says what comes, and the tools are of more use.
            settings().nextWords && settings().suggestions && editor.before(2).isNotEmpty() -> words.next(context(), personal = !isPrivate) { found ->
                if (asked == turn) offer(Offer(words = found.map(::inCase)))
            }
            else -> offer(Offer())
        }
    }

    private fun show(found: Suggestions) {
        val word = typed.toString()
        val correction = shortcut() ?: found.correction.takeIf { mayCorrect() && it != word }
        // What the next space changes is shown to those as well who want no suggestions.
        val others = if (settings().suggestions) found.words.filter { it != word && it != correction } else emptyList()
        when {
            !settings().suggestions && correction == null -> offer(Offer())
            correction != null -> offer(Offer(listOf(correction) + others, typed = word, correction = correction, forWord = true))
            else -> offer(Offer(listOf(word) + others, forWord = true))
        }
    }

    private fun offer(offer: Offer) = onOffer(offer)

    /** The words before the cursor in the same sentence. */
    private fun context() = if (field.suggests) lastWords(editor.before(CONTEXT)) else emptyList()

    /** The cursor stands behind a word, so suggest others for it. */
    private fun resume() {
        if (!field.suggests || !settings().suggestions || editor.hasSelection || !editor.knowsCursor || !keepsWords) return look()
        val left = editor.before(LONGEST_WORD + 1)
        val word = wordAtEnd(left)
        val ends = editor.after(1).firstOrNull()?.isLetterOrDigit() != true
        if (word.isEmpty() || word.length > LONGEST_WORD || !ends) return look()
        if (!editor.composeBefore(word)) return look()
        typed.append(word)
        word.codePoints().forEach { touches += Touch(it) }
        resumed = word
        mayLearn = learning.isAllowed && learning.knows(word)
        before = lastWords(editor.before(CONTEXT + word.length).dropLast(word.length))
        look()
    }

    private fun settle() {
        capitalIfNeeded()
        resume()
    }

    private fun capitalIfNeeded() {
        if (shift == Shift.LOCKED || !settings().capitals || field.capitals == 0) return
        shift = if (editor.wantsCapital()) Shift.ON else Shift.OFF
    }

    private fun reset() {
        turn++
        typed.setLength(0)
        touches.clear()
        swiped = false
        resumed = null
        mayLearn = false
        slidFrom = null
        answer = null
        undo = null
        ownSpace = false
    }

    private fun inTurn(what: () -> Unit) {
        waiting?.addLast(what) ?: what()
    }

    private companion object {
        const val DOUBLE_MS = 700
        const val DOUBLE_SHIFT_MS = 350
        const val LONGEST_WORD = 40
        const val LONGEST_CHARACTER = 64
        const val CONTEXT = 120
        const val LONG = 1000
        const val HUGS_WORD = ".,!?;:)]}%…"
        const val FRENCH_AFTER_SPACE = "!?;:%"
    }
}
