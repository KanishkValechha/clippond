package app.clippond.keyboard.emoji

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyHorizontalGrid
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.keyboard.panel.PanelSearch

/** What was typed and what it finds, in the little room above the keys. */
@Composable
internal fun EmojiSearch(search: PanelSearch, found: List<String>, keys: EmojiKeys) {
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
            IconKey(R.drawable.ic_emoji_back, stringResource(R.string.emoji_search_close)) { search.stop() }
            SearchText(search.text, Modifier.weight(1f))
            if (search.text.isNotEmpty()) {
                IconKey(R.drawable.ic_emoji_clear, stringResource(R.string.emoji_search_clear)) { search.text = "" }
            }
        }
        if (found.isEmpty() && search.text.isNotBlank()) {
            Text(
                stringResource(R.string.emoji_none),
                Modifier.padding(16.dp).semantics { liveRegion = LiveRegionMode.Polite },
                MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium,
            )
        } else {
            Found(found, keys)
        }
    }
}

@Composable
private fun SearchText(text: String, modifier: Modifier) {
    val colors = MaterialTheme.colorScheme
    Row(
        modifier.padding(end = 4.dp).background(colors.surfaceContainer, RoundedCornerShape(20.dp)).padding(12.dp, 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (text.isNotEmpty()) {
            Text(
                text,
                Modifier.weight(1f, fill = false),
                maxLines = 1,
                overflow = TextOverflow.StartEllipsis,
                color = colors.onSurface,
            )
        }
        // It looks like a text field, but the real one is in the app behind.
        Box(Modifier.padding(horizontal = 1.dp).width(2.dp).height(20.dp).background(colors.primary))
        if (text.isEmpty()) {
            Text(stringResource(R.string.emoji_search), maxLines = 1, color = colors.onSurfaceVariant)
        }
    }
}

/** The best are at the left, in one or two rows, whichever fit. */
@Composable
private fun Found(found: List<String>, keys: EmojiKeys) {
    val state = rememberLazyGridState()
    LaunchedEffect(found) { state.scrollToItem(0) }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val rows = (maxHeight / 40.dp).toInt().coerceIn(1, 2)
        LazyHorizontalGrid(
            GridCells.Fixed(rows),
            Modifier.fillMaxWidth().height(minOf(maxHeight, keys.cell * rows)).onPlaced(keys.onPlaced),
            state,
            contentPadding = PaddingValues(horizontal = 4.dp),
        ) {
            items(found.size) { i ->
                EmojiKey(found[i], keys, Modifier.width(keys.cell)) { state.placeOf(i) }
            }
        }
    }
}
