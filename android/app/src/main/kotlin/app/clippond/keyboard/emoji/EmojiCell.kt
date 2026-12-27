package app.clippond.keyboard.emoji

import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.Paint
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** Draws emoji straight onto the canvas. That is much lighter than a text of its own for each. */
internal class EmojiPen(private val paint: Paint) {
    private val middle = paint.fontMetrics.run { (ascent + descent) / 2 }

    fun draw(scope: DrawScope, emoji: String) = with(scope) {
        drawContext.canvas.nativeCanvas.drawText(emoji, size.width / 2, size.height / 2 - middle, paint)
    }
}

/** `grey` is for what isn't chosen. */
@Composable
internal fun rememberPen(height: Dp, grey: Boolean = false): EmojiPen {
    val pixels = with(LocalDensity.current) { height.toPx() }
    return remember(pixels, grey) {
        EmojiPen(
            Paint(Paint.ANTI_ALIAS_FLAG).apply {
                textSize = pixels
                textAlign = Paint.Align.CENTER
                if (grey) colorFilter = ColorMatrixColorFilter(ColorMatrix().apply { setSaturation(0f) })
            },
        )
    }
}

@Composable
internal fun EmojiCell(
    emoji: String,
    name: () -> String,
    pen: EmojiPen,
    modifier: Modifier = Modifier,
    /** For the dot which says that there are more behind a long press. */
    dot: Color = Color.Unspecified,
    holdLabel: String? = null,
    vibrate: Boolean = false,
    onHold: (() -> Unit)? = null,
    onTap: () -> Unit,
) {
    Box(
        modifier
            .clip(ROUND)
            .combinedClickable(
                role = Role.Button,
                onLongClickLabel = holdLabel,
                onLongClick = onHold,
                hapticFeedbackEnabled = vibrate,
                onClick = onTap,
            )
            .semantics { contentDescription = name() }
            .drawBehind {
                pen.draw(this, emoji)
                if (onHold != null) drawCircle(dot, 1.5.dp.toPx(), Offset(size.width - 6.dp.toPx(), size.height - 6.dp.toPx()))
            },
    )
}
