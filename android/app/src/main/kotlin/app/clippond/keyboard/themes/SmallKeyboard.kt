package app.clippond.keyboard.themes

import android.content.Context
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.geometry.Offset
import app.clippond.keyboard.bar.icon
import app.clippond.keyboard.keys.Board
import app.clippond.keyboard.keys.Boards
import app.clippond.keyboard.keys.KeyNames
import app.clippond.keyboard.keys.KeyPainter
import app.clippond.keyboard.keys.Language
import app.clippond.keyboard.keys.Page
import app.clippond.keyboard.look.Colors
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.settings.Tool
import app.clippond.keyboard.typing.Field
import app.clippond.keyboard.typing.Shift

/**
 * The keyboard in these colours, as small as there is room for. The same code draws its keys.
 * If it looks different at night, that is the other half.
 */
@Composable
fun SmallKeyboard(colors: Colors, night: Colors, keyBorders: Boolean, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    Spacer(
        modifier.fillMaxWidth().aspectRatio(WIDTH / HEIGHT).drawWithCache {
            val whole = WIDTH * density
            val keyboards = listOf(colors, night).distinct().map { Drawn(context, it, keyBorders, whole, density) }
            val otherHalf = Path().apply {
                moveTo(size.width * 0.65f, 0f)
                lineTo(size.width, 0f)
                lineTo(size.width, size.height)
                lineTo(size.width * 0.35f, size.height)
            }
            fun DrawScope.draw(keyboard: Drawn) {
                drawRect(keyboard.background)
                scale(size.width / whole, Offset.Zero) {
                    drawIntoCanvas { keyboard.draw(it.nativeCanvas) }
                }
            }
            onDrawBehind {
                draw(keyboards.first())
                if (keyboards.size > 1) clipPath(otherHalf) { draw(keyboards.last()) }
            }
        },
    )
}

private class Drawn(
    context: Context, colors: Colors, keyBorders: Boolean, private val width: Float, private val density: Float,
) {
    val background = Brush.verticalGradient(listOf(Color(colors.background), Color(colors.lower)))
    private val settings = KeyboardSettings(languages = listOf(Language.ENGLISH), hints = false, keyBorders = keyBorders)
    private val painter = KeyPainter(context, colors, settings)
    private val names = KeyNames(context.resources, Language.ENGLISH, Field(), Shift.OFF)
    private val keys = Board.place(
        Boards(settings, Language.ENGLISH, Field(), "").rows(Page.LETTERS), width, (HEIGHT - BAR) * density,
    ).keys
    private val icons = listOf(Tool.CLIPS, Tool.EMOJI, Tool.EDIT, Tool.VOICE, Tool.SETTINGS).mapIndexed { i, tool ->
        context.getDrawable(tool.icon)!!.mutate().apply {
            setTint(colors.onBackground().icons)
            val x = (width * (i + 0.5f) / 5).toInt()
            val y = (BAR * density / 2).toInt()
            val half = (13 * density).toInt()
            setBounds(x - half, y - half, x + half, y + half)
        }
    }

    fun draw(canvas: android.graphics.Canvas) {
        icons.forEach { it.draw(canvas) }
        canvas.translate(0f, BAR * density)
        keys.forEach { painter.draw(canvas, it, names, down = false, lit = false) }
        canvas.translate(0f, -BAR * density)
    }
}

// In dp, before it is made smaller
private const val WIDTH = 360f
private const val HEIGHT = 252f
private const val BAR = 44f
