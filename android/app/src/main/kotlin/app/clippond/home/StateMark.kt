package app.clippond.home

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathOperation
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.dp
import app.clippond.rust.DeviceState
import app.clippond.ui.LocalStateColors

/** A shape for each state, so that nobody has to tell the colours apart. */
@Composable
fun StateMark(state: DeviceState) {
    val colors = LocalStateColors.current
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    Canvas(Modifier.size(12.dp)) {
        val line = Stroke(2.dp.toPx())
        val inset = line.width / 2
        val ring = size.minDimension / 2 - inset
        when (state) {
            DeviceState.CONNECTED -> drawCircle(colors.good)
            DeviceState.CHECKING -> {
                drawCircle(colors.unsure, ring, style = line)
                drawArc(colors.unsure, startAngle = -90f, sweepAngle = 180f, useCenter = true)
            }
            DeviceState.RECONNECTING -> drawArc(
                colors.unsure,
                startAngle = 0f,
                sweepAngle = 250f,
                useCenter = false,
                topLeft = Offset(inset, inset),
                size = size.copy(size.width - line.width, size.height - line.width),
                style = line,
            )
            DeviceState.ASLEEP -> {
                val moon = Path().apply { addOval(Rect(Offset.Zero, size)) }
                val shade = Path().apply { addOval(Rect(Offset(size.width * .38f, -size.height * .12f), size)) }
                drawPath(Path.combine(PathOperation.Difference, moon, shade), quiet)
            }
            DeviceState.NOT_REACHABLE -> drawCircle(quiet, ring, style = line)
        }
    }
}
