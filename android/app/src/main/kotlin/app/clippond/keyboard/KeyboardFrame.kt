package app.clippond.keyboard

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Insets
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.WindowInsets
import android.widget.FrameLayout
import android.widget.ImageButton
import android.widget.LinearLayout
import app.clippond.R
import app.clippond.keyboard.bar.Bar
import app.clippond.keyboard.keys.Board
import app.clippond.keyboard.keys.KeyPad
import app.clippond.keyboard.look.Colors
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.settings.Shape
import kotlin.math.roundToInt

/** Where a floating keyboard is, as parts of the free room. It outlives this view. */
class FloatingPlace(var x: Float = 0.5f, var y: Float = 0.7f)

/**
 * Everything of the keyboard that can be seen: the bar, the keys or a panel below it, and
 * what shows above the keys. It gives the keys their size.
 */
@SuppressLint("ViewConstructor")
class KeyboardFrame(
    context: Context,
    private val settings: KeyboardSettings,
    private val colors: Colors,
    private val keys: KeyPad,
    val bar: Bar,
    photo: Bitmap?,
    private val floating: FloatingPlace,
    private val onShape: (Shape) -> Unit,
) : FrameLayout(context) {
    private val density = resources.displayMetrics.density
    private val landscape = resources.configuration.run { screenWidthDp > screenHeightDp }
    private val onBackground = colors.onBackground()
    private val floats = settings.shape == Shape.FLOATING
    private val oneHand = !landscape && (settings.shape == Shape.LEFT || settings.shape == Shape.RIGHT)

    private val handle = handle()
    private val panel = FrameLayout(context)
    private val keyRow = LinearLayout(context)
    private val below = View(context)
    private val column = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
    private val card = Card(photo)
    /** Along the edges, where a floating keyboard would be under Android's buttons or a camera. */
    private var taken = Insets.NONE

    private val barHeight = (BAR * density).roundToInt()
    /** Without the bar. The same for every page and panel, so that nothing jumps. */
    private val keysHeight: Int

    init {
        val screen = resources.configuration.screenHeightDp * density
        val rows = if (settings.numberRow) 4.8f else 4f
        val row = (if (landscape) LANDSCAPE_ROW else ROW) * density * settings.height / 100
        // The app above has to keep some room as well.
        keysHeight = (rows * row).coerceAtMost(if (landscape) screen * 0.55f - barHeight else screen * 0.6f).roundToInt()

        isMotionEventSplittingEnabled = true
        // Left is left here, also on a phone in Arabic. Only what can be read goes the other way.
        layoutDirection = LAYOUT_DIRECTION_LTR
        bar.layoutDirection = LAYOUT_DIRECTION_LOCALE
        panel.layoutDirection = LAYOUT_DIRECTION_LOCALE
        if (floats) column.addView(handle, LinearLayout.LayoutParams(MATCH, (HANDLE * density).roundToInt()))
        column.addView(bar, LinearLayout.LayoutParams(MATCH, barHeight))
        column.addView(panel, LinearLayout.LayoutParams(MATCH, 0))
        if (settings.shape == Shape.RIGHT && oneHand) keyRow.addView(side(toLeft = true), LinearLayout.LayoutParams(0, MATCH, 1f))
        keyRow.addView(keys.view)
        if (settings.shape == Shape.LEFT && oneHand) keyRow.addView(side(toLeft = false), LinearLayout.LayoutParams(0, MATCH, 1f))
        column.addView(keyRow, LinearLayout.LayoutParams(MATCH, WRAP))
        column.addView(below, LinearLayout.LayoutParams(MATCH, 0))
        card.addView(column, LayoutParams(MATCH, WRAP))
        card.addView(keys.above, LayoutParams(MATCH, MATCH))
        addView(card, LayoutParams(MATCH, WRAP, Gravity.BOTTOM or Gravity.START))
    }

    /** In place of the keys, or in a low strip above them if `withKeys`. Null goes back to the keys. */
    fun showPanel(view: View?, withKeys: Boolean = false) {
        if (panel.getChildAt(0) !== view) {
            panel.removeAllViews()
            view?.let { panel.addView(it, LayoutParams(MATCH, MATCH)) }
        }
        panel.layoutParams = panel.layoutParams.apply {
            height = when {
                view == null -> 0
                withKeys -> (SEARCH_PANEL * density).roundToInt()
                // The panel has its own header, so it takes the place of the bar too.
                else -> keysHeight + barHeight
            }
        }
        bar.visibility = if (view == null) VISIBLE else GONE
        keyRow.visibility = if (view == null || withKeys) VISIBLE else GONE
    }

    /** The part of the window that belongs to the keyboard. The app has the rest. */
    fun bounds(into: Rect) {
        into.set(0, 0, card.width, card.height)
        offsetDescendantRectToMyCoords(card, into)
        into.offset(card.translationX.toInt(), card.translationY.toInt())
        val at = IntArray(2)
        getLocationInWindow(at)
        into.offset(at[0], at[1])
    }

    /** A new one takes the place of the old one after a change of the settings, and Android doesn't tell it by itself. */
    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        requestApplyInsets()
    }

    override fun onApplyWindowInsets(insets: WindowInsets): WindowInsets {
        // The buttons that Android adds below a keyboard count as a caption bar.
        val bars = insets.getInsets(
            WindowInsets.Type.navigationBars() or WindowInsets.Type.displayCutout() or WindowInsets.Type.captionBar(),
        )
        if (floats) {
            taken = bars
            requestLayout()
            return WindowInsets.CONSUMED
        }
        val bottom = bars.bottom + (settings.bottomGap * density).roundToInt()
        if (below.layoutParams.height != bottom) {
            below.layoutParams = below.layoutParams.apply { height = bottom }
            // When the window first opens, Android has settled its height before it says this, and
            // lays it out with the old one. The lowest keys would be behind Android's own buttons.
            post(::requestLayout)
        }
        column.setPadding(bars.left, 0, bars.right, 0)
        return WindowInsets.CONSUMED
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val width = MeasureSpec.getSize(widthMeasureSpec)
        val room = width - column.paddingLeft - column.paddingRight
        val cardWidth = if (floats) minOf(width * 0.86f, FLOATING_WIDTH * density) else width.toFloat()
        val keysWidth = when {
            floats -> cardWidth
            oneHand -> room * Board.ONE_HAND
            else -> room.toFloat()
        }
        keys.resize(keysWidth.toInt().toFloat(), keysHeight * if (floats) 0.9f else 1f)
        card.layoutParams = (card.layoutParams as LayoutParams).apply {
            this.width = if (floats) cardWidth.toInt() else MATCH
        }
        // A floating keyboard can go anywhere, so it needs all of the window.
        val height = if (floats) MeasureSpec.makeMeasureSpec(resources.displayMetrics.heightPixels, MeasureSpec.EXACTLY) else heightMeasureSpec
        super.onMeasure(widthMeasureSpec, height)
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        super.onLayout(changed, left, top, right, bottom)
        keys.above.keysTop = keyRow.top.toFloat()
        keys.above.keysLeft = (keyRow.left + keys.view.left).toFloat()
        if (floats) putCard()
    }

    private fun putCard() {
        card.translationX = taken.left + restX * floating.x
        // It is laid out at the bottom.
        card.translationY = -taken.bottom - restY * (1 - floating.y)
    }

    /** How far a floating keyboard can go. */
    private val restX get() = (width - taken.left - taken.right - card.width).coerceAtLeast(0)
    private val restY get() = (height - taken.top - taken.bottom - card.height).coerceAtLeast(0)

    private fun side(toLeft: Boolean) = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        gravity = Gravity.CENTER
        val swap = if (toLeft) Shape.LEFT else Shape.RIGHT
        addView(button(R.drawable.ic_tool_swap, R.string.other_side) { onShape(swap) }, square())
        addView(button(R.drawable.ic_tool_expand, R.string.wide_keyboard) { onShape(Shape.FULL) }, square())
    }

    private fun button(icon: Int, label: Int, onClick: () -> Unit) = ImageButton(context).apply {
        setImageResource(icon)
        imageTintList = android.content.res.ColorStateList.valueOf(onBackground.ink)
        contentDescription = resources.getString(label)
        background = null
        setOnClickListener { onClick() }
    }

    private fun square() = (48 * density).toInt().let { LinearLayout.LayoutParams(it, it) }

    @SuppressLint("ClickableViewAccessibility")
    private fun handle() = LinearLayout(context).apply {
        gravity = Gravity.CENTER_VERTICAL
        var fromX = 0f
        var fromY = 0f
        val grip = button(R.drawable.ic_tool_move, R.string.move_keyboard) {}
        grip.setOnTouchListener { _, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    fromX = e.x
                    fromY = e.y
                }
                MotionEvent.ACTION_MOVE -> {
                    // Not by its place on the screen, which Android 13 gets wrong beside a camera.
                    val x = card.translationX + e.x - fromX - taken.left
                    val y = card.translationY + e.y - fromY + taken.bottom
                    floating.x = (x / restX.coerceAtLeast(1)).coerceIn(0f, 1f)
                    floating.y = (1 + y / restY.coerceAtLeast(1)).coerceIn(0f, 1f)
                    putCard()
                }
                // The system asks again which part of the window is ours.
                MotionEvent.ACTION_UP -> this@KeyboardFrame.requestLayout()
            }
            true
        }
        addView(grip, LinearLayout.LayoutParams(0, MATCH, 1f))
        addView(button(R.drawable.ic_tool_expand, R.string.wide_keyboard) { onShape(Shape.FULL) }, LinearLayout.LayoutParams((48 * density).toInt(), MATCH))
    }

    /** The background, with the user's picture if they chose one. */
    @SuppressLint("ViewConstructor")
    private inner class Card(private val picture: Bitmap?) : FrameLayout(context) {
        private val matrix = Matrix()
        private val paint = Paint(Paint.FILTER_BITMAP_FLAG)
        private val dim = Paint().apply {
            color = colors.background
            alpha = settings.photoDim * 255 / 100
        }

        init {
            setWillNotDraw(false)
            clipToOutline = floats
            background = GradientDrawable().apply {
                val top = this@KeyboardFrame.colors.background
                colors = intArrayOf(top, this@KeyboardFrame.colors.lower)
                if (floats) {
                    cornerRadius = 18 * density
                    // On a dark app, nobody would see its shadow.
                    setStroke(density.roundToInt(), onBackground.other)
                }
            }
            if (floats) elevation = 8 * density
        }

        override fun onDraw(canvas: Canvas) {
            val p = picture ?: return
            val scale = maxOf(width / p.width.toFloat(), height / p.height.toFloat())
            matrix.setScale(scale, scale)
            matrix.postTranslate((width - p.width * scale) / 2, (height - p.height * scale) / 2)
            canvas.drawBitmap(p, matrix, paint)
            canvas.drawRect(0f, 0f, width.toFloat(), height.toFloat(), dim)
        }
    }

    private companion object {
        const val MATCH = LayoutParams.MATCH_PARENT
        const val WRAP = LayoutParams.WRAP_CONTENT

        // In dp
        const val BAR = 44
        const val ROW = 55f
        const val LANDSCAPE_ROW = 42f
        const val HANDLE = 26
        const val SEARCH_PANEL = 150
        const val FLOATING_WIDTH = 360
    }
}
