package app.clippond.keyboard.emoji

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.dp
import app.clippond.R

/** All forms of an emoji. Those of two people make a square: one person goes down, the other to the right. */
@Composable
internal fun BoxScope.ToneChooser(
    emoji: Emoji,
    chosen: String,
    pressed: IntRect,
    pen: EmojiPen,
    name: (String) -> String,
    onClose: () -> Unit,
    onChoose: (String) -> Unit,
) {
    val forms = emoji.forms()
    val columns = if (emoji.two != null) 5 else 6
    OverPanel(stringResource(R.string.emoji_tones), stringResource(R.string.emoji_close), pressed, onClose) {
        LazyVerticalGrid(
            GridCells.Adaptive(CELL),
            Modifier.padding(4.dp).width(CELL * columns),
        ) {
            itemsIndexed(
                forms,
                // The yellow one stands alone above the square.
                span = { i, _ -> GridItemSpan(if (i == 0 && emoji.two != null) maxLineSpan else 1) },
            ) { _, form ->
                val isChosen = form == chosen
                val mark = if (isChosen) {
                    Modifier.background(MaterialTheme.colorScheme.secondaryContainer, ROUND)
                } else {
                    Modifier
                }
                EmojiCell(
                    form,
                    { name(form) },
                    pen,
                    mark.size(CELL).semantics { selected = isChosen },
                ) { onChoose(form) }
            }
        }
    }
}

private val CELL = 48.dp
