package app.clippond.keyboard.bar

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.content.res.ColorStateList
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.HorizontalScrollView
import android.widget.ImageButton
import android.widget.LinearLayout
import android.widget.TextView
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.core.graphics.drawable.toDrawable
import app.clippond.R
import app.clippond.keyboard.look.Colors
import app.clippond.keyboard.settings.Tool
import app.clippond.keyboard.typing.Offer

interface BarListener {
    fun onWord(word: String)
    fun onForget(word: String)
    fun onTool(tool: Tool)
    fun onPasteCopied()
}

/**
 * The line above the keys. It shows words while there are some to choose from, what the
 * phone's password manager offers, or else the tools.
 */
@SuppressLint("ViewConstructor")
class Bar(
    context: Context,
    colors: Colors,
    private val tools: List<Tool>,
    private val listener: BarListener,
) : LinearLayout(context) {
    private val density = resources.displayMetrics.density
    private val colors = colors.onBackground()
    private var offer = Offer()
    private var copied: String? = null
    private var filled: List<View> = emptyList()
    private var private = false
    /** The user asked for the tools although there are words. */
    private var toolsWanted = false
    private var asking: String? = null
    private var shown: Any? = null

    /** The same three are used again for every letter, as making new ones takes time. */
    private val words = List(3) { wordView() }
    private val pictures = List(2) { wordView() }

    init {
        orientation = HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        setPadding(px(4), 0, px(4), 0)
        show()
    }

    fun offer(new: Offer) {
        if (new == offer && asking == null) return
        if (new.forWord) {
            // Whoever types didn't want what was offered before.
            copied = null
            filled = emptyList()
        }
        if (new.words.isEmpty()) toolsWanted = false
        offer = new
        asking = null
        show()
    }

    /** What was copied a moment ago, or null. */
    fun offerCopied(text: String?) {
        if (copied == text) return
        copied = text
        show()
    }

    /** Buttons that another app drew, such as those of a password manager. */
    fun fill(views: List<View>) {
        filled = views
        shown = null
        show()
    }

    fun setPrivate(on: Boolean) {
        if (private == on) return
        private = on
        shown = null
        show()
    }

    fun reset() {
        toolsWanted = false
        asking = null
        filled = emptyList()
        offer = Offer()
        show()
    }

    private fun show() {
        val question = asking
        when {
            question != null -> showQuestion(question)
            filled.isNotEmpty() -> showFilled()
            offer.words.isNotEmpty() && !toolsWanted && (offer.forWord || copied == null) -> showWords()
            else -> showTools()
        }
    }

    private fun showWords() {
        if (shown != "words") {
            start("words")
            addView(button(R.drawable.ic_tool_more, R.string.bar_tools) { toolsWanted = true; show() }, square())
            words.forEachIndexed { i, view ->
                if (i > 0) addView(View(context).apply { setBackgroundColor(colors.other) }, LayoutParams(px(1), px(20)))
                addView(view, LayoutParams(0, MATCH, 1f))
            }
            pictures.forEach { addView(it, LayoutParams(px(42), MATCH)) }
            if (Tool.CLIPS in tools) addView(tool(Tool.CLIPS), square())
        }
        val plain = offer.words.filter { word -> word.any(Char::isLetterOrDigit) }
        val drawn = offer.words.filterNot { word -> word.any(Char::isLetterOrDigit) }
        // The best one is in the middle, where the thumbs are.
        val typed = offer.typed
        val order = if (typed != null) listOf(typed, plain.getOrNull(0), plain.getOrNull(1))
        else listOf(plain.getOrNull(1), plain.getOrNull(0), plain.getOrNull(2))
        words.forEachIndexed { i, view -> fill(view, order[i], keeps = typed != null && i == 0) }
        pictures.forEachIndexed { i, view ->
            fill(view, drawn.getOrNull(i), keeps = false)
            view.visibility = if (drawn.getOrNull(i) == null) View.GONE else View.VISIBLE
        }
    }

    private fun fill(view: TextView, word: String?, keeps: Boolean) {
        val corrects = word != null && word == offer.correction
        view.text = if (keeps) "“$word”" else word.orEmpty()
        view.contentDescription = when {
            word == null -> null
            keeps -> resources.getString(R.string.bar_keep, word)
            corrects -> resources.getString(R.string.bar_correct, word)
            else -> word
        }
        view.typeface = if (corrects) Typeface.DEFAULT_BOLD else Typeface.DEFAULT
        view.setTextColor(if (corrects) colors.accent else colors.ink)
        view.isClickable = word != null
        view.isLongClickable = word != null
        view.importantForAccessibility =
            if (word == null) View.IMPORTANT_FOR_ACCESSIBILITY_NO else View.IMPORTANT_FOR_ACCESSIBILITY_YES
        view.setOnClickListener { word?.let(listener::onWord) }
        view.setOnLongClickListener {
            if (word != null && word.any(Char::isLetter)) {
                asking = word
                show()
            }
            true
        }
    }

    private fun showQuestion(word: String) {
        start("question")
        addView(
            wordView().apply {
                text = resources.getString(R.string.bar_forget_question, word)
                gravity = Gravity.CENTER_VERTICAL or Gravity.START
                isSingleLine = false
                maxLines = 2
                ellipsize = TextUtils.TruncateAt.END
                setPadding(px(12), 0, px(8), 0)
            },
            LayoutParams(0, MATCH, 1f),
        )
        fun answer(@StringRes label: Int, what: () -> Unit) = addView(
            wordView().apply {
                setText(label)
                setTextColor(colors.accent)
                // It would shrink in a place that is as wide as the word.
                setAutoSizeTextTypeWithDefaults(TextView.AUTO_SIZE_TEXT_TYPE_NONE)
                setTextSize(TypedValue.COMPLEX_UNIT_DIP, 16f)
                setPadding(px(14), 0, px(14), 0)
                setOnClickListener { asking = null; what(); show() }
            },
            LayoutParams(WRAP, MATCH),
        )
        answer(R.string.cancel) {}
        answer(R.string.bar_forget) { listener.onForget(word) }
    }

    private fun showFilled() {
        if (shown == "filled") return
        start("filled")
        val row = LinearLayout(context).apply { gravity = Gravity.CENTER_VERTICAL }
        filled.forEach { view ->
            (view.parent as? ViewGroup)?.removeView(view)
            // Android has given the view the size of what is drawn in it, and it can't find that by itself.
            val size = view.layoutParams ?: LayoutParams(WRAP, WRAP)
            row.addView(view, LayoutParams(size.width, size.height).apply { marginStart = px(4) })
        }
        addView(
            scrolling(row),
            LayoutParams(0, MATCH, 1f),
        )
        addView(
            button(R.drawable.ic_tool_close, R.string.bar_close) { filled = emptyList(); show() },
            square(),
        )
    }

    private fun showTools() {
        start("tools")
        if (offer.words.isNotEmpty()) {
            addView(button(R.drawable.ic_tool_back, R.string.bar_words) { toolsWanted = false; show() }, square())
        }
        copied?.let { addView(copiedChip(it), LayoutParams(0, px(34), 2.4f).apply { marginEnd = px(4) }) }
        if (private) {
            addView(
                button(R.drawable.ic_tool_private, R.string.bar_private_on, colors.accent) {
                    listener.onTool(Tool.PRIVATE)
                },
                LayoutParams(0, MATCH, 1f),
            )
        }
        addTools(tools.filterNot { it == Tool.PRIVATE && private })
    }

    /** They share the room that is left. More than fit into it can be scrolled. */
    private fun addTools(shown: List<Tool>) {
        val fits = if (copied == null) 8 else 5
        if (shown.size <= fits) return shown.forEach { addView(tool(it), LayoutParams(0, MATCH, 1f)) }
        val row = LinearLayout(context)
        // Half a button at the end shows that there are more.
        val room = resources.displayMetrics.widthPixels / (fits + if (copied == null) 0.5f else 2f)
        shown.forEach { row.addView(tool(it), LayoutParams(room.toInt(), MATCH)) }
        addView(scrolling(row), LayoutParams(0, MATCH, fits.toFloat()))
    }

    private fun scrolling(row: View) = HorizontalScrollView(context).apply {
        isHorizontalScrollBarEnabled = false
        addView(row)
    }

    private fun copiedChip(text: String) = TextView(context).apply {
        this.text = text
        contentDescription = resources.getString(R.string.bar_paste, text)
        isSingleLine = true
        ellipsize = TextUtils.TruncateAt.END
        gravity = Gravity.CENTER_VERTICAL
        // The bar is as low with large text, as the keys need the room.
        setTextSize(TypedValue.COMPLEX_UNIT_DIP, 16f)
        setTextColor(colors.ink)
        setPadding(px(10), 0, px(12), 0)
        compoundDrawablePadding = px(6)
        val icon = context.getDrawable(R.drawable.ic_tool_paste)!!.mutate().apply {
            setTint(colors.accent)
            setBounds(0, 0, px(18), px(18))
        }
        setCompoundDrawables(icon, null, null, null)
        val round = GradientDrawable().apply { cornerRadius = 17 * density }.also { it.setColor(colors.key) }
        background = RippleDrawable(ColorStateList.valueOf(colors.pressed), round, null)
        setOnClickListener { listener.onPasteCopied() }
    }

    private fun tool(tool: Tool) = button(tool.icon, tool.label) { listener.onTool(tool) }

    private fun button(@DrawableRes icon: Int, @StringRes label: Int, tint: Int = colors.icons, onClick: () -> Unit) =
        ImageButton(context).apply {
            setImageResource(icon)
            imageTintList = ColorStateList.valueOf(tint)
            contentDescription = resources.getString(label)
            tooltipText = contentDescription
            background = ripple()
            setPadding(0, 0, 0, 0)
            setOnClickListener { onClick() }
        }

    private fun wordView() = TextView(context).apply {
        gravity = Gravity.CENTER
        isSingleLine = true
        ellipsize = TextUtils.TruncateAt.MIDDLE
        textSize = 17f
        // It has one line of its own height, whatever the size of text.
        setAutoSizeTextTypeUniformWithConfiguration(11, 20, 1, TypedValue.COMPLEX_UNIT_DIP)
        setTextColor(colors.ink)
        setPadding(px(6), 0, px(6), 0)
        background = ripple()
    }

    private fun ripple() =
        RippleDrawable(ColorStateList.valueOf(colors.pressed), null, colors.pressed.toDrawable())

    private fun start(what: String) {
        shown = what
        removeAllViews()
    }

    private fun square() = LayoutParams(px(42), MATCH)
    private fun px(dp: Int) = (dp * density).toInt()

    private companion object {
        const val MATCH = LayoutParams.MATCH_PARENT
        const val WRAP = LayoutParams.WRAP_CONTENT
    }
}
