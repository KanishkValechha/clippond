package app.clippond.keyboard.stickers

import android.graphics.Bitmap
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.Typeface
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import androidx.annotation.StringRes
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.core.graphics.createBitmap
import androidx.core.graphics.withTranslation
import app.clippond.R

enum class CutShape(@param:StringRes val title: Int) {
    SQUARE(R.string.sticker_square),
    ROUND(R.string.sticker_round),
    OUTLINE(R.string.sticker_outline),
}

/**
 * Which part of a picture becomes a sticker, and the text on it. The sticker is a
 * square, and everything here is measured in its width, so 0.5 is the middle.
 */
@Stable
class Cut(val picture: Bitmap) {
    var shape by mutableStateOf(CutShape.SQUARE)
    var text by mutableStateOf("")

    /** At 1 the whole picture fits. */
    var zoom by mutableFloatStateOf(1f)
        private set

    /** Where the middle of the picture is. */
    var middle by mutableStateOf(Offset(0.5f, 0.5f))
        private set

    /** Points in the picture, so that they move with it. */
    var outline by mutableStateOf(emptyList<Offset>())

    private val scale get() = zoom / maxOf(picture.width, picture.height)
    private val half get() = Offset(picture.width / 2f, picture.height / 2f)

    fun inPicture(point: Offset): Offset = (point - middle) / scale + half

    /** What is under the fingers stays there. */
    fun move(by: Offset, zoomBy: Float, around: Offset) {
        val fixed = inPicture(around)
        zoom = (zoom * zoomBy).coerceIn(1f, MOST_ZOOM)
        val moved = around + by - (fixed - half) * scale
        // The middle of the sticker is never empty.
        val reach = half * scale
        middle = Offset(moved.x.coerceIn(0.5f - reach.x, 0.5f + reach.x), moved.y.coerceIn(0.5f - reach.y, 0.5f + reach.y))
    }

    private fun matrix(side: Float) = Matrix().apply {
        postTranslate(-half.x, -half.y)
        postScale(scale * side, scale * side)
        postTranslate(middle.x * side, middle.y * side)
    }

    private fun path(side: Float) = when {
        shape == CutShape.ROUND -> Path().apply { addOval(RectF(0f, 0f, side, side), Path.Direction.CW) }
        shape == CutShape.OUTLINE && outline.size > 2 -> smooth(outline).apply { transform(matrix(side)) }
        else -> Path().apply { addRect(RectF(0f, 0f, side, side), Path.Direction.CW) }
    }

    /** For the editor, also what is left out, but pale. */
    fun drawWhole(canvas: Canvas, side: Float) = canvas.drawBitmap(picture, matrix(side), Paint(SMOOTH).apply { alpha = 70 })

    fun draw(canvas: Canvas, side: Float) {
        val paint = Paint(SMOOTH)
        // Outside of the picture there is nothing.
        paint.shader = BitmapShader(picture, Shader.TileMode.DECAL, Shader.TileMode.DECAL)
            .apply { setLocalMatrix(matrix(side)) }
        canvas.drawPath(path(side), paint)
        if (text.isNotBlank()) drawText(canvas, side)
    }

    /** The finished sticker without empty borders. Null if nothing is left of the picture. */
    fun make(): Bitmap? {
        val side = StickerFiles.SIDE
        val whole = createBitmap(side, side)
        draw(Canvas(whole), side.toFloat())
        return whole.trimmed()
    }

    /** White with a dark edge, which can be read on anything, along the lower edge. */
    private fun drawText(canvas: Canvas, side: Float) {
        val margin = side * 0.04f
        val paint = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
            typeface = Typeface.DEFAULT_BOLD
            strokeJoin = Paint.Join.ROUND
        }
        fun layout(size: Float): StaticLayout {
            paint.textSize = side * size
            return StaticLayout.Builder.obtain(text.trim(), 0, text.trim().length, paint, (side - 2 * margin).toInt())
                .setAlignment(Layout.Alignment.ALIGN_CENTER)
                .setIncludePad(false)
                .build()
        }
        // The largest that needs no third line and breaks no word. One after the other, as they share the paint.
        val layout = SIZES.asSequence().map(::layout).firstOrNull { it.lineCount <= 2 && it.keepsWords() }
            ?: layout(SIZES.last())
        canvas.withTranslation(margin, side - margin - layout.height) {
            paint.style = Paint.Style.STROKE
            paint.strokeWidth = paint.textSize * 0.18f
            paint.color = Color.BLACK
            layout.draw(this)
            paint.style = Paint.Style.FILL
            paint.color = Color.WHITE
            layout.draw(this)
        }
    }

    companion object {
        const val MOST_ZOOM = 8f
        const val MOST_TEXT = 60
        private const val SMOOTH = Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG
        private val SIZES = listOf(0.18f, 0.15f, 0.12f, 0.1f, 0.08f)
    }
}

private fun Layout.keepsWords() = (1..<lineCount).all { text[getLineStart(it) - 1].isWhitespace() }

/** A closed curve that bends at each point instead of breaking there. */
private fun smooth(points: List<Offset>) = Path().apply {
    fun between(a: Offset, b: Offset) = (a + b) / 2f
    val start = between(points.last(), points.first())
    moveTo(start.x, start.y)
    points.forEachIndexed { i, point ->
        val end = between(point, points[(i + 1) % points.size])
        quadTo(point.x, point.y, end.x, end.y)
    }
    close()
}

private fun Bitmap.trimmed(): Bitmap? {
    val pixels = IntArray(width * height)
    getPixels(pixels, 0, width, 0, 0, width, height)
    var (left, top, right, bottom) = listOf(width, height, -1, -1)
    pixels.forEachIndexed { i, pixel ->
        if (pixel ushr 24 > 8) {
            left = minOf(left, i % width)
            right = maxOf(right, i % width)
            top = minOf(top, i / width)
            bottom = maxOf(bottom, i / width)
        }
    }
    return if (right < 0) null else Bitmap.createBitmap(this, left, top, right - left + 1, bottom - top + 1)
}
