package app.clippond.keyboard.emoji

import androidx.annotation.DrawableRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.keyboard.keys.Does
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.typing.Feedback
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

internal val ROUND = RoundedCornerShape(12.dp)

@Composable
internal fun PanelKey(
    label: String,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
    content: @Composable BoxScope.() -> Unit,
) {
    Box(
        modifier
            .sizeIn(minWidth = 44.dp, minHeight = 48.dp)
            .clip(ROUND)
            .clickable(role = Role.Button, onClick = onClick)
            .semantics { contentDescription = label },
        Alignment.Center,
        content = content,
    )
}

@Composable
internal fun IconKey(@DrawableRes icon: Int, label: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    PanelKey(label, modifier.sizeIn(minWidth = 48.dp), onClick) {
        Icon(painterResource(icon), null, tint = MaterialTheme.colorScheme.onSurface)
    }
}

/** One of several to choose from, such as a group of emoji or a page. */
@Composable
internal fun TabKey(
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable BoxScope.() -> Unit,
) {
    val chosen = if (selected) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent
    Box(
        modifier
            .sizeIn(minWidth = 44.dp, minHeight = 48.dp)
            .selectable(selected, role = Role.Tab, onClick = onClick)
            .semantics { contentDescription = label }
            .padding(horizontal = 2.dp, vertical = 5.dp)
            .background(chosen, ROUND),
        Alignment.Center,
        content = content,
    )
}

/**
 * Goes on for as long as it is held, and feels like the one among the letters. `onDelete`
 * says false if there was nothing to delete.
 */
@Composable
internal fun DeleteKey(settings: KeyboardSettings, modifier: Modifier = Modifier, onDelete: () -> Boolean) {
    val view = LocalView.current
    val feedback by rememberUpdatedState(remember(view, settings) { Feedback(view.context, settings) })
    val delete by rememberUpdatedState(onDelete)
    val label = stringResource(R.string.emoji_delete)
    val press = { again: Boolean ->
        if (!again) feedback.key(view, Does.Delete)
        if (delete() && again) feedback.step(view)
    }
    Box(
        modifier
            .sizeIn(minWidth = 48.dp, minHeight = 48.dp)
            .semantics {
                contentDescription = label
                role = Role.Button
                onClick { press(false); true }
            }
            .pointerInput(Unit) {
                coroutineScope {
                    awaitEachGesture {
                        awaitFirstDown().consume()
                        press(false)
                        val repeating = launch {
                            delay(400)
                            while (isActive) {
                                press(true)
                                delay(60)
                            }
                        }
                        waitForUpOrCancellation()
                        repeating.cancel()
                    }
                }
            },
        Alignment.Center,
    ) {
        Icon(painterResource(R.drawable.ic_emoji_delete), null, tint = MaterialTheme.colorScheme.onSurface)
    }
}

/**
 * Something that opens over the panel, close to what was pressed. It is part of the
 * panel, as the window of a keyboard can't reliably open others.
 */
@Composable
internal fun BoxScope.OverPanel(
    title: String,
    close: String,
    pressed: IntRect,
    onClose: () -> Unit,
    content: @Composable () -> Unit,
) {
    Box(
        Modifier
            .matchParentSize()
            .background(MaterialTheme.colorScheme.background.copy(alpha = 0.6f))
            .clickable(interactionSource = null, indication = null, onClickLabel = close, onClick = onClose)
            .semantics { contentDescription = close },
    )
    Layout(
        {
            Surface(
                Modifier.semantics { paneTitle = title },
                shape = RoundedCornerShape(16.dp),
                color = MaterialTheme.colorScheme.surfaceContainerHigh,
                shadowElevation = 6.dp,
                content = content,
            )
        },
        Modifier.matchParentSize().padding(4.dp),
    ) { measurables, space ->
        val card = measurables.single().measure(Constraints(maxWidth = space.maxWidth, maxHeight = space.maxHeight))
        layout(space.maxWidth, space.maxHeight) {
            val above = pressed.top - card.height
            val y = if (above >= 0) above else pressed.bottom
            card.place(
                (pressed.center.x - card.width / 2).coerceIn(0, space.maxWidth - card.width),
                y.coerceIn(0, space.maxHeight - card.height),
            )
        }
    }
}
