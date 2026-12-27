package app.clippond.keyboard.stickers

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.clippond.R

/** One screen to turn a picture into a sticker. Saving right away keeps the whole picture. */
@Composable
fun StickerEditor(cut: Cut, saving: Boolean, onCancel: () -> Unit, onSave: () -> Unit) {
    val landscape = LocalConfiguration.current.run { screenWidthDp > screenHeightDp }
    BoxWithConstraints(
        Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.background)
            .systemBarsPadding()
            .imePadding(),
    ) {
        // Above the keyboard of a phone on its side, there may be room for the text and no more.
        val onlyText = maxHeight < 200.dp
        val room = if (onlyText) maxHeight else (maxHeight - 64.dp) / 2
        Column(Modifier.fillMaxSize()) {
            if (!onlyText) Header(saving, onCancel, onSave)
            // Not by the room there is, as the text would lose the focus when the keyboard comes.
            if (landscape) {
                Row(Modifier.fillMaxSize().padding(horizontal = 16.dp), Arrangement.spacedBy(16.dp)) {
                    if (!onlyText) Picture(cut, Modifier.weight(1f))
                    Controls(cut, onlyText, Modifier.weight(1f).verticalScroll(rememberScrollState()))
                }
            } else {
                Column(Modifier.fillMaxSize().padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp)) {
                    if (!onlyText) Picture(cut, Modifier.weight(1f))
                    // The picture keeps half, however large the text is.
                    Controls(cut, onlyText, Modifier.heightIn(max = room).verticalScroll(rememberScrollState()))
                }
            }
        }
    }
}

@Composable
private fun Header(saving: Boolean, onCancel: () -> Unit, onSave: () -> Unit) {
    Row(Modifier.fillMaxWidth().padding(8.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        TextButton(onCancel, Modifier.heightIn(min = 48.dp)) { Text(stringResource(R.string.sticker_cancel)) }
        Text(
            stringResource(R.string.sticker_edit),
            Modifier.weight(1f, fill = false).semantics { heading() },
            MaterialTheme.colorScheme.onBackground,
            style = MaterialTheme.typography.titleMedium,
        )
        Button(onSave, Modifier.heightIn(min = 48.dp), enabled = !saving) { Text(stringResource(R.string.sticker_save)) }
    }
}

@Composable
private fun Picture(cut: Cut, modifier: Modifier) {
    val label = stringResource(R.string.sticker_picture)
    BoxWithConstraints(modifier.fillMaxSize(), Alignment.Center) {
        Spacer(
            Modifier
                .size(minOf(maxWidth, maxHeight))
                .clip(RoundedCornerShape(16.dp))
                .background(MaterialTheme.colorScheme.surfaceContainer)
                .semantics { contentDescription = label }
                .pointerInput(cut) { moveOrDraw(cut) }
                .drawBehind {
                    val canvas = drawContext.canvas.nativeCanvas
                    cut.drawWhole(canvas, size.width)
                    cut.draw(canvas, size.width)
                },
        )
    }
}

/** One finger draws the outline if there is to be one. Otherwise, and with two, the picture moves. */
private suspend fun PointerInputScope.moveOrDraw(cut: Cut) = awaitEachGesture {
    val side = size.width.toFloat()
    val before = cut.outline
    var draws = cut.shape == CutShape.OUTLINE
    var line = listOf(cut.inPicture(awaitFirstDown().position / side))
    do {
        val event = awaitPointerEvent()
        val fingers = event.changes.filter { it.pressed }
        if (draws && fingers.size > 1) {
            draws = false
            cut.outline = before
        }
        if (draws) {
            fingers.firstOrNull()?.let { line = line + cut.inPicture(it.position / side) }
            cut.outline = line
        } else if (fingers.isNotEmpty()) {
            val centre = event.calculateCentroid(useCurrent = false)
            if (centre != Offset.Unspecified) cut.move(event.calculatePan() / side, event.calculateZoom(), centre / side)
        }
        event.changes.forEach { it.consume() }
    } while (fingers.isNotEmpty())
    // That was a tap.
    if (draws && line.size < 8) cut.outline = before
}

@Composable
private fun Controls(cut: Cut, onlyText: Boolean, modifier: Modifier) {
    Column(modifier.fillMaxWidth().padding(bottom = 12.dp), Arrangement.spacedBy(8.dp)) {
        if (!onlyText) Shapes(cut)
        OutlinedTextField(
            cut.text,
            { cut.text = it.take(Cut.MOST_TEXT) },
            Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.sticker_text)) },
            singleLine = true,
        )
    }
}

@Composable
private fun Shapes(cut: Cut) {
    val help = when {
        cut.shape != CutShape.OUTLINE -> R.string.sticker_move_help
        cut.outline.isEmpty() -> R.string.sticker_outline_help
        else -> R.string.sticker_outline_done
    }
    Text(
        stringResource(help),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyMedium,
    )
    FlowRow(Modifier.selectableGroup(), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
        for (shape in CutShape.entries) {
            FilterChip(
                cut.shape == shape,
                { cut.shape = shape },
                { Text(stringResource(shape.title)) },
                Modifier.heightIn(min = 48.dp),
            )
        }
    }
}
