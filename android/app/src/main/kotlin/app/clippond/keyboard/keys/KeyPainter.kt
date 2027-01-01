package app.clippond.keyboard.keys

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.drawable.Drawable
import androidx.core.graphics.ColorUtils
import app.clippond.keyboard.look.BLACK
import app.clippond.keyboard.look.Colors
import app.clippond.keyboard.look.onKeys
import app.clippond.keyboard.look.readable
import app.clippond.keyboard.settings.KeyboardSettings

/** Draws keys. It makes nothing new while drawing. */
class KeyPainter(
    private val context: Context,
    theme: Colors,
    private val settings: KeyboardSettings,
) {
    private val colors = theme.onKeys(settings.keyBorders, settings.photoDim.takeIf { settings.photo })
    private val density = context.resources.displayMetrics.density
    // The keys have only so much room for people who read large text.
    private val scale = settings.textSize / 100f * context.resources.configuration.fontScale.coerceIn(0.9f, 1.25f)
    private val form = colors.style
    private val gapX = 0.5f * form.gap * density
    private val gapY = 0.8f * form.gap * density
    private val corner = form.corner * density
    /** A round corner leaves less room for a hint. */
    private val hintEdge = (7.5f + 0.25f * (form.corner - 12).coerceAtLeast(0)) * density
    private val depth = form.depth * density

    private val face = RectF()
    private val side = RectF()
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val line = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = form.outline * density
        color = colors.outline
    }
    private val text = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG).apply {
        textAlign = Paint.Align.CENTER
        typeface = form.typeface()
    }
    private val icons = HashMap<Int, Drawable?>()

    /** Without borders, the letters stand on the background, as they do on the user's picture. */
    private val bare = !settings.keyBorders
    /** Whether enter looks different from the letters. */
    private val enterStandsOut = colors.enter != colors.key
    private val pressedInk = readable(colors.ink, colors.pressed, 3.0)
    private val pressedEnter = readable(colors.onEnter, colors.pressed, 3.0)

    fun draw(canvas: Canvas, placed: PlacedKey, names: KeyNames, down: Boolean, lit: Boolean) {
        val key = placed.key
        if (key.look == Look.HIDDEN) return
        val pressed = down || lit
        val sinks = if (pressed) depth else 0f
        val left = placed.left + gapX
        val right = placed.right - gapX
        val top = placed.top + gapY + sinks
        val bottom = placed.bottom - gapY - depth + sinks
        val main = key.look == Look.MAIN
        val standsOut = main && enterStandsOut
        if (!bare || pressed || standsOut || key.look == Look.SPACE) {
            val round = if (main && form.roundEnter) minOf(right - left, bottom - top) / 2 else corner
            val colour = when {
                pressed -> colors.pressed
                main -> colors.enter
                key.look == Look.OTHER -> colors.other
                else -> colors.key
            }
            if (depth > 0 && !pressed && Color.alpha(colour) > 0) {
                // Only what shows below the key, as the key may be see-through.
                fill.color = ColorUtils.blendARGB(colour, BLACK, 0.4f)
                face.set(left, top, right, bottom)
                side.set(left, top, right, bottom + depth)
                canvas.drawDoubleRoundRect(side, round, round, face, round, round, fill)
            }
            fill.color = colour
            canvas.drawRoundRect(left, top, right, bottom, round, round, fill)
            if (form.outline > 0 && !standsOut) canvas.drawRoundRect(left, top, right, bottom, round, round, line)
        }
        val ink = when {
            main -> if (pressed) pressedEnter else colors.onEnter
            pressed -> pressedInk
            key.look == Look.OTHER -> colors.otherInk
            else -> colors.ink
        }
        label(canvas, placed, names, ink, bottom - top, sinks - depth / 2)
        if (settings.hints && key.hint != null) hint(canvas, key.hint, right, top)
    }

    private fun label(canvas: Canvas, placed: PlacedKey, names: KeyNames, ink: Int, height: Float, lower: Float) {
        val key = placed.key
        val icon = names.icon(key)
        if (icon != 0) {
            val half = (12 * density * scale).coerceAtMost(height * 0.36f).toInt()
            val x = placed.centerX.toInt()
            val y = (placed.centerY + lower).toInt()
            icons.getOrPut(icon) { context.getDrawable(icon)?.mutate() }?.apply {
                setTint(ink)
                setBounds(x - half, y - half, x + half, y + half)
                draw(canvas)
            }
            return
        }
        val label = names.shown(key)
        val quiet = key.does == Does.Space
        // On a page of numbers it is one of the other keys.
        text.color = if (key.look == Look.SPACE) colors.quiet else ink
        text.textSize = height * scale * when {
            quiet -> 0.28f
            '\n' in label -> 0.27f
            label.length > 2 -> 0.31f
            else -> 0.50f
        }
        val room = placed.right - placed.left - 2 * gapX - 5 * density
        val lines = label.split('\n')
        val widest = lines.maxOf(text::measureText)
        if (widest > room) text.textSize *= room / widest
        val step = text.textSize * 1.05f
        // The middle of a small letter or a digit, so that both look centred.
        var y = placed.centerY + lower + text.textSize * 0.35f - step * (lines.size - 1) / 2
        for (part in lines) {
            canvas.drawText(part, placed.centerX, y, text)
            y += step
        }
    }

    private fun hint(canvas: Canvas, hint: String, right: Float, top: Float) {
        text.color = colors.quiet
        text.textSize = 11 * density * scale
        canvas.drawText(hint, right - hintEdge, top + 12 * density, text)
    }
}
