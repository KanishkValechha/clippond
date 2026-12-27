package app.clippond.keyboard.keys

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.drawable.Drawable
import android.graphics.Typeface
import app.clippond.keyboard.look.Colors
import app.clippond.keyboard.settings.KeyboardSettings

/** Draws keys. It makes nothing new while drawing. */
class KeyPainter(
    private val context: Context,
    private val colors: Colors,
    private val settings: KeyboardSettings,
) {
    private val density = context.resources.displayMetrics.density
    // The keys have only so much room for people who read large text.
    private val scale = settings.textSize / 100f * context.resources.configuration.fontScale.coerceIn(0.9f, 1.25f)
    private val gapX = 2.5f * density
    private val gapY = 4f * density
    private val corner = 7f * density

    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val line = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = density
        color = colors.quiet
    }
    private val text = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG).apply { textAlign = Paint.Align.CENTER }
    private val medium = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    private val icons = HashMap<Int, Drawable?>()

    /** Without borders, the letters stand on the background, as they do on the user's picture. */
    private val bare = !settings.keyBorders
    private val outlined = colors.key == colors.background

    fun draw(canvas: Canvas, placed: PlacedKey, names: KeyNames, down: Boolean, lit: Boolean) {
        val key = placed.key
        if (key.look == Look.HIDDEN) return
        val left = placed.left + gapX
        val right = placed.right - gapX
        val top = placed.top + gapY
        val bottom = placed.bottom - gapY
        val main = key.look == Look.MAIN
        fill.color = when {
            main -> colors.accent
            down || lit -> colors.pressed
            key.look == Look.OTHER -> colors.other
            else -> colors.key
        }
        if (settings.photo && !main && !down && !lit) fill.alpha = if (bare) 0 else PHOTO_ALPHA
        val shows = !bare || main || down || lit || key.look == Look.SPACE
        if (main) {
            val round = minOf(right - left, bottom - top) / 2
            canvas.drawRoundRect(left, top, right, bottom, round, round, fill)
        } else if (shows) {
            canvas.drawRoundRect(left, top, right, bottom, corner, corner, fill)
            if (outlined) canvas.drawRoundRect(left, top, right, bottom, corner, corner, line)
        }
        label(canvas, placed, names, main, bottom - top)
        if (settings.hints && key.hint != null) hint(canvas, key.hint, right, top)
    }

    private fun label(canvas: Canvas, placed: PlacedKey, names: KeyNames, main: Boolean, height: Float) {
        val key = placed.key
        val icon = names.icon(key)
        val ink = if (main) colors.onAccent else colors.ink
        if (icon != 0) {
            val half = (12 * density * scale).coerceAtMost(height * 0.36f).toInt()
            val x = placed.centerX.toInt()
            val y = placed.centerY.toInt()
            icons.getOrPut(icon) { context.getDrawable(icon)?.mutate() }?.apply {
                setTint(ink)
                setBounds(x - half, y - half, x + half, y + half)
                draw(canvas)
            }
            return
        }
        val label = names.shown(key)
        val quiet = key.does == Does.Space
        text.color = if (quiet) colors.quiet else ink
        text.typeface = if (key.look == Look.LETTER) Typeface.DEFAULT else medium
        text.textSize = height * scale * when {
            quiet -> 0.28f
            '\n' in label -> 0.27f
            label.length > 2 -> 0.31f
            else -> 0.50f
        }
        val room = placed.right - placed.left - 4 * gapX
        val lines = label.split('\n')
        val widest = lines.maxOf(text::measureText)
        if (widest > room) text.textSize *= room / widest
        val step = text.textSize * 1.05f
        // The middle of a small letter or a digit, so that both look centred.
        var y = placed.centerY + text.textSize * 0.35f - step * (lines.size - 1) / 2
        for (part in lines) {
            canvas.drawText(part, placed.centerX, y, text)
            y += step
        }
    }

    private fun hint(canvas: Canvas, hint: String, right: Float, top: Float) {
        text.color = colors.quiet
        text.typeface = Typeface.DEFAULT
        text.textSize = 11 * density * scale
        canvas.drawText(hint, right - 7.5f * density, top + 12 * density, text)
    }

    private companion object {
        const val PHOTO_ALPHA = 150
    }
}
