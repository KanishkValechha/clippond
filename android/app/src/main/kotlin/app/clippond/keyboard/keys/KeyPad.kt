package app.clippond.keyboard.keys

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.text.TextPaint
import app.clippond.R
import app.clippond.keyboard.look.Colors
import app.clippond.keyboard.settings.HoldSpace
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.settings.Shape
import app.clippond.keyboard.typing.Feedback
import app.clippond.keyboard.typing.Field
import app.clippond.keyboard.typing.FieldKind
import app.clippond.keyboard.typing.Shift
import java.util.Currency
import java.util.Locale

/** What the keys ask for. */
interface KeyTarget {
    /** `x` and `y` in letter widths and rows, or NaN. */
    fun type(text: String, x: Float, y: Float)
    fun space()
    fun enter()
    /** False if nothing was deleted. */
    fun delete(wholeWord: Boolean): Boolean
    fun selectWords(count: Int)
    fun deleteSelection()
    /** False if there was no way to go. */
    fun moveCursor(steps: Int): Boolean
    /** The finger that moved it is up. */
    fun cursorDone()
    fun pressShift()
    fun releaseShift()
    fun swipe(path: FloatArray)
    fun edit(how: EditKey)
    fun openEmoji()
    fun use(language: Language)
    fun chooseKeyboard()
    val selecting: Boolean
}

/** The keys as a whole: which page shows, what the fingers do there, and what comes of it. */
class KeyPad(
    private val context: Context,
    private val settings: KeyboardSettings,
    private val colors: Colors,
    val above: AboveKeys,
    private val target: KeyTarget,
) : FingerListener {
    private val feedback = Feedback(context, settings)
    private val fingers = Fingers(this, HandlerLater())
    val view = KeysView(context, KeyPainter(context, colors, settings), fingers)

    private var field = Field()
    private var language = settings.languages.first()
    private var shift = Shift.OFF
    private var width = 0f
    private var height = 0f

    var page = Page.LETTERS
        private set
    private var peekedFrom: Page? = null

    /** Told when the letters move, as the word engine has to know where they are. */
    var onLetters: (Board) -> Unit = {}

    private var choices: Choices? = null
    private var onChoice: (Int) -> Unit = {}
    /** The choices of a long press in place of the keys, for TalkBack. */
    private var spokenChoices: List<String>? = null

    init {
        view.onSpokenTap = ::onSpokenTap
        view.onSpokenLongPress = ::onSpokenLongPress
        view.lit = { it.does == Does.Edit(EditKey.SELECT) && target.selecting }
    }

    /** `hasCursor` is false where text can only be added at the end. */
    fun start(field: Field, language: Language, hasCursor: Boolean = true) {
        this.field = field
        this.language = language
        fingers.settings = FingerSettings(
            settings.longPressMs.toLong(),
            swipe = settings.swipe && language.hasWords && field.suggests,
            holdOnSpace = settings.holdSpace == HoldSpace.CURSOR && hasCursor,
            slideOnSpace = settings.slideOnSpace && hasCursor,
            settings.slideOnDelete,
        )
        showFirst()
    }

    /** The page that suits the field. */
    fun showFirst() = show(
        when (field.kind) {
            FieldKind.NUMBER -> Page.NUMBERS
            FieldKind.PHONE -> Page.PHONE
            else -> Page.LETTERS
        },
    )

    fun resize(width: Float, height: Float) {
        if (width == this.width && height == this.height) return
        this.width = width
        this.height = height
        place()
    }

    fun show(page: Page) {
        this.page = page
        place()
    }

    fun setShift(new: Shift) {
        if (shift == new) return
        shift = new
        fingers.boardOrNull?.let { view.show(it, names()) }
    }

    fun redraw() = view.invalidate()

    private fun place() {
        if (width <= 0) return
        spokenChoices = null
        val rows = Boards(settings, language, field, currency).rows(page)
        val shape = if (settings.shape == Shape.SPLIT && page != Page.NUMBERS && page != Page.PHONE) Shape.SPLIT else Shape.FULL
        val board = Board.place(rows, width, height, shape)
        view.show(board, names())
        if (page == Page.LETTERS) onLetters(board)
    }

    private fun names() = KeyNames(context.resources, language, field, if (page == Page.LETTERS) shift else Shift.OFF)

    // What the fingers did

    override fun onDown(key: PlacedKey, again: Boolean) {
        view.press(key)
        if (!again) feedback.key(view, key.key.does)
        val label = names().shown(key.key)
        val shows = settings.popup && !field.isPassword && key.key.does is Does.Type && label.isNotEmpty()
        above.showBubble(key.takeIf { shows }, label)
    }

    override fun onLetGo() {
        view.press(null)
        above.showBubble(null, "")
    }

    override fun onTap(key: PlacedKey, x: Float, y: Float) {
        val board = fingers.board
        when (val does = key.key.does) {
            is Does.Type -> {
                spokenChoices = null
                val text = key.key.shifted?.takeIf { shift != Shift.OFF } ?: does.text
                if (key.key.isLetter) target.type(text, board.inWidths(x), board.inRows(y))
                else target.type(text, Float.NaN, Float.NaN)
            }
            is Does.Show -> if (peekedFrom == null) show(does.page)
            is Does.Edit -> target.edit(does.how).also { redraw() }
            Does.Space -> {
                target.space()
                // After a sign, people mostly go on with a word.
                if (page.isSigns) show(Page.LETTERS)
            }
            Does.Enter -> target.enter().also { if (page.isSigns) show(Page.LETTERS) }
            Does.Emoji -> target.openEmoji()
            Does.NextLanguage -> target.use(nextLanguage())
            Does.Delete -> target.delete(wholeWord = false)
            Does.Shift -> target.pressShift()
        }
    }

    private val Page.isSigns get() = this == Page.SYMBOLS || this == Page.MORE_SYMBOLS || this == Page.MATH

    private fun nextLanguage() = settings.languages.let { it[(it.indexOf(language) + 1) % it.size] }

    override fun onShiftDown() = target.pressShift()

    override fun onShiftUp(used: Boolean) {
        if (used) target.releaseShift()
    }

    override fun onDelete(times: Int) {
        val deleted = target.delete(wholeWord = times >= Fingers.FAST_AFTER)
        // The press itself has been felt already.
        if (deleted && times > 0) feedback.step(view)
    }

    override fun onLongPress(key: PlacedKey): Boolean {
        if (key.key.does == Does.Space) {
            if (settings.holdSpace != HoldSpace.LANGUAGES) return false
            if (settings.languages.size < 2) {
                target.chooseKeyboard()
                return true
            }
        }
        val (texts, action) = choicesFor(key.key) ?: return false
        feedback.longPress(view)
        above.showBubble(null, "")
        onChoice = action
        choices = Choices(texts, key, cellWidth(texts), CELL_HEIGHT * density, width, highest = -above.keysTop).also(above::showChoices)
        return true
    }

    private fun choicesFor(key: Key): Pair<List<String>, (Int) -> Unit>? = when {
        key.does == Does.Space || key.does == Does.NextLanguage -> {
            val languages = settings.languages
            languages.map { it.ownName } + context.getString(R.string.other_keyboards) to { i ->
                languages.getOrNull(i)?.let(target::use) ?: target.chooseKeyboard()
            }
        }
        key.more.isEmpty() -> null
        else -> {
            val names = names()
            val texts = key.more.map(names::choice)
            texts to { i -> target.type(texts[i], Float.NaN, Float.NaN) }
        }
    }

    private fun cellWidth(texts: List<String>): Float {
        // The paint has a density of its own, which means something else.
        val paint = TextPaint().also {
            it.textSize = 15 * density * settings.textSize / 100
            it.typeface = colors.style.typeface()
        }
        val widest = texts.filter { it.length > 2 }.maxOfOrNull(paint::measureText) ?: 0f
        return maxOf(CELL_WIDTH * density, widest + 16 * density)
    }

    override fun onChoiceMove(x: Float, y: Float) {
        val c = choices ?: return
        val before = c.chosen
        c.moveTo(x, y)
        if (c.chosen != before) {
            feedback.step(view)
            above.invalidate()
        }
    }

    override fun onChoiceDone() {
        val chosen = choices?.chosen ?: -1
        choices = null
        above.showChoices(null)
        if (chosen >= 0) onChoice(chosen)
    }

    override fun onCursorStart(held: Boolean) {
        if (held) feedback.longPress(view)
        // The keys do nothing now but tell how far the finger goes.
        view.alpha = CURSOR_ALPHA
    }

    override fun onCursor(steps: Int) {
        if (target.moveCursor(steps)) feedback.step(view)
    }

    override fun onCursorDone() {
        view.alpha = 1f
        target.cursorDone()
    }

    override fun onDeleteWords(words: Int) {
        feedback.step(view)
        target.selectWords(words)
    }

    override fun onDeleteWordsDone() = target.deleteSelection()

    override fun onPeek(page: Page) {
        peekedFrom = this.page
        show(page)
    }

    override fun onPeekDone() {
        peekedFrom?.let(::show)
        peekedFrom = null
    }

    override fun onSwipe(path: Path) {
        if (settings.swipeTrail) above.showPath(path)
    }

    override fun onSwipeDone(path: Path) {
        above.showPath(null)
        val board = fingers.board
        target.swipe(
            FloatArray(path.size) { i ->
                if (i % 2 == 0) board.inWidths(path.points[i]) else board.inRows(path.points[i])
            },
        )
    }

    override fun onCancel() {
        choices = null
        peekedFrom = null
        view.press(null)
        above.showBubble(null, "")
        above.showChoices(null)
        above.showPath(null)
    }

    fun cancel() = fingers.cancel()

    // TalkBack

    private fun onSpokenTap(key: PlacedKey) {
        feedback.key(view, key.key.does)
        val chosen = spokenChoices?.indexOf(key.key.label) ?: -1
        if (chosen >= 0) {
            onChoice(chosen)
            show(page)
        } else {
            onTap(key, key.centerX, key.centerY)
        }
    }

    private fun onSpokenLongPress(key: PlacedKey) {
        val (texts, action) = choicesFor(key.key) ?: return
        onChoice = action
        val keys = texts.map { Key(Does.Type(it), it, look = Look.OTHER) }
        val rows = keys.chunked(4).map(::Row) + Row(listOf(Key(Does.Show(page), "ABC", look = Look.OTHER)))
        view.show(Board.place(rows, width, height), names())
        spokenChoices = texts
    }

    private val density = context.resources.displayMetrics.density

    /** The sign of the money that is used where the phone is, and "$" where it is only an abbreviation. */
    private val currency: String by lazy {
        val here = Locale.getDefault()
        val sign = try {
            Currency.getInstance(here).getSymbol(here)
        } catch (_: IllegalArgumentException) {
            "$"
        }
        sign.takeIf { it.length == 1 } ?: "$"
    }

    private class HandlerLater : Later {
        private val handler = Handler(Looper.getMainLooper())
        override fun run(afterMs: Long, what: () -> Unit) {
            cancel()
            handler.postDelayed(what, afterMs)
        }
        override fun cancel() = handler.removeCallbacksAndMessages(null)
    }

    private companion object {
        const val CELL_WIDTH = 40
        const val CELL_HEIGHT = 48
        const val CURSOR_ALPHA = 0.35f
    }
}
