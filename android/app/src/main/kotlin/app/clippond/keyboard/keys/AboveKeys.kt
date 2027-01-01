package app.clippond.keyboard.keys

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.view.View
import app.clippond.keyboard.look.Colors
import app.clippond.keyboard.look.contrast

/** What shows over the keys and the bar: the key under the finger, the choices of a long press, and the drawn line. */
@SuppressLint("ViewConstructor")
class AboveKeys(context: Context, private val colors: Colors, private val textScale: Float) : View(context) {
    private val density = resources.displayMetrics.density
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val text = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG).apply {
        textAlign = Paint.Align.CENTER
        typeface = colors.style.typeface()
    }
    /** So that a menu is about as round as the keys. */
    private val round = (colors.style.corner + 3).coerceAtMost(18) * density
    private val over = colors.over
    private val framed = contrast(over, colors.background) < 1.1
    private val trail = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        color = colors.accent
    }

    /** Where the keys begin in here. */
    var keysTop = 0f
    var keysLeft = 0f

    private var bubble: PlacedKey? = null
    private var bubbleText = ""
    private var choices: Choices? = null
    private var path: Path? = null

    init {
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        // The shadow is ours to draw, and nothing here is ever touched.
        isClickable = false
    }

    /** It covers the keyboard, but must not make it any larger. */
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) = setMeasuredDimension(
        if (MeasureSpec.getMode(widthMeasureSpec) == MeasureSpec.EXACTLY) MeasureSpec.getSize(widthMeasureSpec) else 0,
        if (MeasureSpec.getMode(heightMeasureSpec) == MeasureSpec.EXACTLY) MeasureSpec.getSize(heightMeasureSpec) else 0,
    )

    fun showBubble(key: PlacedKey?, label: String) {
        if (bubble == null && key == null) return
        bubble = key
        bubbleText = label
        invalidate()
    }

    fun showChoices(new: Choices?) {
        if (choices == null && new == null) return
        choices = new
        invalidate()
    }

    fun showPath(new: Path?) {
        if (path == null && new == null) return
        path = new
        invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        canvas.translate(keysLeft, keysTop)
        path?.let { drawPath(canvas, it) }
        bubble?.let { drawBubble(canvas, it) }
        choices?.let { drawChoices(canvas, it) }
    }

    private fun drawBubble(canvas: Canvas, key: PlacedKey) {
        val halfWidth = maxOf((key.right - key.left) / 2, 24 * density)
        val height = 54 * density
        val bottom = key.top + 2 * density
        val x = key.centerX.coerceIn(halfWidth - keysLeft, width - keysLeft - halfWidth)
        val top = (bottom - height).coerceAtLeast(-keysTop)
        box(canvas, x - halfWidth, top, x + halfWidth, top + height)
        text.color = colors.ink
        text.textSize = 28 * density * textScale
        canvas.drawText(bubbleText, x, top + height / 2 + text.textSize * 0.35f, text)
    }

    private fun drawChoices(canvas: Canvas, c: Choices) {
        val top = c.top
        val pad = 3 * density
        box(canvas, c.left - pad, top - pad, c.left + c.width + pad, top + c.height + pad)
        c.texts.forEachIndexed { i, choice ->
            val left = c.left + c.columnOf(i) * c.cellWidth
            val cellTop = top + c.height - (c.rowOf(i) + 1) * c.cellHeight
            val chosen = i == c.chosen
            if (chosen) {
                fill.color = colors.accent
                // With many rows there is less room for each.
                val gap = c.cellHeight / 16
                canvas.drawRoundRect(
                    left + pad, cellTop + gap, left + c.cellWidth - pad, cellTop + c.cellHeight - gap,
                    round - pad, round - pad, fill,
                )
            }
            text.color = if (chosen) colors.onAccent else colors.ink
            text.textSize = ((if (choice.length > 2) 15 else 22) * density * textScale).coerceAtMost(c.cellHeight * 0.8f)
            canvas.drawText(
                choice, left + c.cellWidth / 2, cellTop + c.cellHeight / 2 + text.textSize * 0.35f, text,
            )
        }
    }

    private fun box(canvas: Canvas, left: Float, top: Float, right: Float, bottom: Float) {
        fill.color = if (framed) colors.ink else SHADOW
        val edge = density * if (framed) 1f else 1.5f
        canvas.drawRoundRect(left - edge, top - edge, right + edge, bottom + edge, round, round, fill)
        fill.color = over
        canvas.drawRoundRect(left, top, right, bottom, round, round, fill)
    }

    /** The newest part, which gets thinner towards its end. */
    private fun drawPath(canvas: Canvas, p: Path) {
        val first = maxOf(0, p.size - 2 * TRAIL_POINTS)
        var i = first
        while (i + 3 < p.size) {
            val age = (i - first).toFloat() / (p.size - first)
            trail.strokeWidth = (2 + 6 * age) * density
            trail.alpha = (60 + 160 * age).toInt()
            canvas.drawLine(p.points[i], p.points[i + 1], p.points[i + 2], p.points[i + 3], trail)
            i += 2
        }
    }

    private companion object {
        const val SHADOW = 0x40000000
        const val TRAIL_POINTS = 40
    }
}
