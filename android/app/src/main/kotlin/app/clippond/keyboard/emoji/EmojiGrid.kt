package app.clippond.keyboard.emoji

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import app.clippond.R

/** What one tab leads to. `group` is null for the recent ones. */
internal class Section(val group: EmojiGroup?, val emoji: List<String>, val start: Int) {
    val title get() = group?.title ?: R.string.emoji_recents
    val end get() = start + 1 + emoji.size
}

/** The recent emoji, then each group. A heading takes one place in the grid. */
internal fun sectionsOf(recents: List<String>, book: EmojiBook?, form: (Emoji) -> String): List<Section> = buildList {
    if (recents.isNotEmpty()) add(Section(null, recents, 0))
    book?.groups?.forEach { (group, emoji) -> add(Section(group, emoji.map(form), lastOrNull()?.end ?: 0)) }
}

/** How emoji are drawn, named and pressed, wherever the panel shows them. */
@Immutable
internal class EmojiKeys(
    val book: EmojiBook?,
    val pen: EmojiPen,
    val cell: Dp,
    val vibrate: Boolean,
    val name: (String) -> String,
    val onTap: (String) -> Unit,
    /** Gets the place of what was held, in the grid. */
    val onHold: (String, IntRect) -> Unit,
    /** Tells where the grid is. */
    val onPlaced: (LayoutCoordinates) -> Unit,
)

@Composable
internal fun EmojiGrid(sections: List<Section>, keys: EmojiKeys, state: LazyGridState) {
    LazyVerticalGrid(
        GridCells.Adaptive(keys.cell),
        Modifier.fillMaxSize().onPlaced(keys.onPlaced),
        state,
        contentPadding = PaddingValues(horizontal = 4.dp),
    ) {
        for (section in sections) {
            item(span = { GridItemSpan(maxLineSpan) }, contentType = "heading") { SectionHeading(section.title) }
            emoji(section.emoji, section.start + 1, keys, state)
        }
    }
}

private fun LazyGridScope.emoji(shown: List<String>, start: Int, keys: EmojiKeys, state: LazyGridState) {
    items(shown.size, contentType = { "emoji" }) { i ->
        EmojiKey(shown[i], keys, Modifier.height(keys.cell)) { state.placeOf(start + i) }
    }
}

/** An emoji which shows its skin tones when held, if it has any. */
@Composable
internal fun EmojiKey(text: String, keys: EmojiKeys, modifier: Modifier, place: () -> IntRect) {
    val hasTones = keys.book?.find(text)?.one != null
    EmojiCell(
        text,
        { keys.name(text) },
        keys.pen,
        modifier,
        dot = MaterialTheme.colorScheme.outline,
        holdLabel = if (hasTones) stringResource(R.string.emoji_tones) else null,
        vibrate = keys.vibrate,
        onHold = if (hasTones) ({ keys.onHold(text, place()) }) else null,
        onTap = { keys.onTap(text) },
    )
}

internal fun LazyGridState.placeOf(index: Int): IntRect {
    val item = layoutInfo.visibleItemsInfo.firstOrNull { it.index == index } ?: return IntRect.Zero
    return IntRect(item.offset, IntSize(item.size.width, item.size.height))
}

@Composable
internal fun SectionHeading(title: Int) {
    Text(
        stringResource(title),
        Modifier
            .heightIn(min = 26.dp)
            .padding(start = 8.dp, top = 6.dp, bottom = 2.dp)
            .semantics { heading() },
        MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.labelMedium,
    )
}
