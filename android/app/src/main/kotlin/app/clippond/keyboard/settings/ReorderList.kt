package app.clippond.keyboard.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import app.clippond.R

/**
 * Rows to put in order: by dragging the handle, or with the menu of a row, which works
 * with TalkBack and switches too. `onRemove` is null while nothing may be removed.
 */
@Composable
fun <T : Any> ReorderList(
    items: List<T>,
    name: @Composable (T) -> String,
    onMove: (T, by: Int) -> Unit,
    onRemove: ((T) -> Unit)?,
    icon: ((T) -> Int)? = null,
    below: @Composable (T) -> Unit = {},
) {
    val now by rememberUpdatedState(items)
    val move by rememberUpdatedState(onMove)
    val heights = remember { mutableStateMapOf<T, Int>() }
    var dragged by remember { mutableStateOf<T?>(null) }
    var moved by remember { mutableFloatStateOf(0f) }

    fun drag(item: T, by: Float) {
        moved += by
        val at = now.indexOf(item)
        val step = if (moved > 0) 1 else -1
        val neighbour = now.getOrNull(at + step)?.let(heights::get) ?: return
        if (moved * step > neighbour / 2) {
            moved -= step * neighbour
            move(item, step)
        }
    }

    items.forEachIndexed { i, item ->
        key(item) {
            val isDragged = item == dragged
            if (i > 0) HorizontalDivider()
            Row(
                Modifier
                    .fillMaxWidth()
                    .onSizeChanged { heights[item] = it.height }
                    .zIndex(if (isDragged) 1f else 0f)
                    .graphicsLayer { translationY = if (isDragged) moved else 0f }
                    .background(
                        if (isDragged) MaterialTheme.colorScheme.surfaceContainerHighest
                        else MaterialTheme.colorScheme.surfaceContainer,
                    )
                    .padding(horizontal = 4.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(
                    Modifier.size(48.dp).pointerInput(item) {
                        detectVerticalDragGestures(
                            onDragStart = {
                                dragged = item
                                moved = 0f
                            },
                            onDragEnd = { dragged = null },
                            onDragCancel = { dragged = null },
                        ) { change, by ->
                            change.consume()
                            drag(item, by)
                        }
                    },
                    Alignment.Center,
                ) {
                    Icon(
                        painterResource(R.drawable.ic_set_drag), null,
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                icon?.let { Icon(painterResource(it(item)), null, Modifier.padding(end = 16.dp)) }
                Column(Modifier.weight(1f).padding(vertical = 8.dp)) {
                    Text(name(item))
                    below(item)
                }
                RowMenu(
                    name(item),
                    onUp = { onMove(item, -1) }.takeIf { i > 0 },
                    onDown = { onMove(item, 1) }.takeIf { i < items.lastIndex },
                    onRemove = onRemove?.let { { it(item) } },
                )
            }
        }
    }
}

@Composable
private fun RowMenu(name: String, onUp: (() -> Unit)?, onDown: (() -> Unit)?, onRemove: (() -> Unit)?) {
    var open by remember { mutableStateOf(false) }
    if (onUp == null && onDown == null && onRemove == null) return
    Box {
        IconButton({ open = true }) {
            Icon(painterResource(R.drawable.ic_tool_more), stringResource(R.string.set_move_or_remove, name))
        }
        DropdownMenu(open, { open = false }) {
            @Composable
            fun item(label: Int, action: (() -> Unit)?) {
                if (action != null) DropdownMenuItem(
                    { Text(stringResource(label)) },
                    {
                        open = false
                        action()
                    },
                )
            }
            item(R.string.set_move_up, onUp)
            item(R.string.set_move_down, onDown)
            item(R.string.remove, onRemove)
        }
    }
}

/** With `item` moved that many places, as far as the list goes. */
fun <T> List<T>.moved(item: T, by: Int): List<T> {
    val from = indexOf(item)
    if (from < 0) return this
    return toMutableList().apply { add((from + by).coerceIn(0, lastIndex), removeAt(from)) }
}
