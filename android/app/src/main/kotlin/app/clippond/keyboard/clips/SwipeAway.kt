package app.clippond.keyboard.clips

import androidx.compose.animation.core.animate
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import kotlin.math.sign

/** Follows the finger to either side. Past the middle, or with a quick flick, it is gone. */
@Composable
internal fun Modifier.swipeAway(enabled: Boolean, gone: () -> Unit): Modifier {
    var shift by remember { mutableFloatStateOf(0f) }
    var width by remember { mutableIntStateOf(0) }
    val quick = with(LocalDensity.current) { 800.dp.toPx() }
    return onSizeChanged { width = it.width }
        .graphicsLayer {
            translationX = shift
            alpha = if (width == 0) 1f else 1f - (abs(shift) / width).coerceIn(0f, 1f)
        }
        .draggable(
            rememberDraggableState { shift += it },
            Orientation.Horizontal,
            enabled,
            onDragStopped = { speed ->
                val flicked = abs(speed) > quick && speed.sign == shift.sign
                val away = flicked || abs(shift) > width / 2f
                animate(shift, if (away) shift.sign * width else 0f, speed) { value, _ -> shift = value }
                if (away) gone()
            },
        )
}
