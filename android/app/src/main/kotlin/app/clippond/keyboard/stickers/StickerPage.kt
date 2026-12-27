package app.clippond.keyboard.stickers

import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.keyboard.emoji.OverPanel
import app.clippond.keyboard.emoji.ROUND
import app.clippond.keyboard.emoji.placeOf
import kotlinx.coroutines.delay

@Immutable
class StickerActions(
    /** Puts it into the app. */
    val insert: (Sticker) -> Unit,
    /** Lets the user choose pictures, or GIFs if true. */
    val add: (Boolean) -> Unit,
    val setFavourite: (Sticker, Boolean) -> Unit,
    val delete: (Sticker) -> Unit,
    val bringBack: (Sticker) -> Unit,
)

/** Either the stickers or the GIFs. */
@Composable
internal fun StickerPage(all: List<Sticker>, gifs: Boolean, actions: StickerActions) {
    val shown = remember(all, gifs) { all.filter { it.isGif == gifs } }
    var held by remember(gifs) { mutableStateOf<Pair<Sticker, IntRect>?>(null) }
    var deleted by remember(gifs) { mutableStateOf<Sticker?>(null) }
    Box(Modifier.fillMaxSize()) {
        if (shown.isEmpty()) {
            Nothing(gifs) { actions.add(gifs) }
        } else {
            val state = rememberLazyGridState()
            LazyVerticalGrid(
                GridCells.Adaptive(TILE),
                Modifier.fillMaxSize(),
                state,
                contentPadding = PaddingValues(6.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                item(contentType = "add") { AddTile(gifs) { actions.add(gifs) } }
                itemsIndexed(shown, key = { _, it -> it.file.name }, contentType = { _, _ -> "sticker" }) { i, sticker ->
                    StickerTile(sticker, i + 1, onHold = { held = sticker to state.placeOf(i + 1) }) {
                        actions.insert(sticker)
                    }
                }
            }
        }
        held?.let { (sticker, place) ->
            StickerMenu(sticker, place, { held = null }, actions.setFavourite) {
                actions.delete(it)
                deleted = it
            }
        }
        deleted?.let { sticker ->
            Deleted(sticker, { deleted = null }) {
                actions.bringBack(sticker)
                deleted = null
            }
        }
    }
}

private val TILE = 72.dp

@Composable
private fun AddTile(gifs: Boolean, onClick: () -> Unit) {
    val label = stringResource(if (gifs) R.string.sticker_add_gifs else R.string.sticker_add)
    Box(
        Modifier
            .aspectRatio(1f)
            .clip(ROUND)
            .background(MaterialTheme.colorScheme.secondaryContainer)
            .combinedClickable(role = Role.Button, onClick = onClick)
            .semantics { contentDescription = label },
        Alignment.Center,
    ) {
        Icon(painterResource(R.drawable.ic_sticker_add), null, tint = MaterialTheme.colorScheme.onSecondaryContainer)
    }
}

/** Stickers have no names, so TalkBack tells them apart by their place. */
@Composable
private fun StickerTile(sticker: Sticker, number: Int, onHold: () -> Unit, onTap: () -> Unit) {
    val name = stringResource(if (sticker.isGif) R.string.sticker_gif_number else R.string.sticker_number, number)
    val favourite = stringResource(R.string.sticker_favourite)
    Box(
        Modifier
            .aspectRatio(1f)
            .clip(ROUND)
            .combinedClickable(
                role = Role.Button,
                onLongClickLabel = stringResource(R.string.sticker_more),
                onLongClick = onHold,
                onClick = onTap,
            )
            .semantics { contentDescription = if (sticker.favourite) "$name, $favourite" else name },
    ) {
        StickerPicture(sticker.file, TILE, Modifier.fillMaxSize().padding(2.dp))
        if (sticker.favourite) {
            Icon(
                painterResource(R.drawable.ic_sticker_star_full),
                null,
                Modifier
                    .align(Alignment.TopEnd)
                    .padding(2.dp)
                    .background(MaterialTheme.colorScheme.background, ROUND)
                    .padding(2.dp)
                    .size(14.dp),
                MaterialTheme.colorScheme.primary,
            )
        }
    }
}

@Composable
private fun BoxScope.StickerMenu(
    sticker: Sticker,
    place: IntRect,
    onClose: () -> Unit,
    onFavourite: (Sticker, Boolean) -> Unit,
    onDelete: (Sticker) -> Unit,
) {
    OverPanel(stringResource(R.string.sticker_more), stringResource(R.string.emoji_close), place, onClose) {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            val (icon, label) = if (sticker.favourite) {
                R.drawable.ic_sticker_star_full to R.string.sticker_no_favourite
            } else {
                R.drawable.ic_sticker_star to R.string.sticker_make_favourite
            }
            MenuRow(icon, label) {
                onFavourite(sticker, !sticker.favourite)
                onClose()
            }
            MenuRow(R.drawable.ic_sticker_delete, R.string.sticker_delete) {
                onDelete(sticker)
                onClose()
            }
        }
    }
}

@Composable
private fun MenuRow(icon: Int, label: Int, onClick: () -> Unit) {
    Row(
        Modifier
            .combinedClickable(role = Role.Button, onClick = onClick)
            .heightIn(min = 48.dp)
            .padding(horizontal = 16.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Icon(painterResource(icon), null)
        Text(stringResource(label))
    }
}

/** Goes away by itself, later for someone who needs more time to reach it. */
@Composable
private fun BoxScope.Deleted(sticker: Sticker, onGone: () -> Unit, onUndo: () -> Unit) {
    val accessibility = LocalAccessibilityManager.current
    LaunchedEffect(sticker) {
        val usual = 5000L
        delay(accessibility?.calculateRecommendedTimeoutMillis(usual, containsText = true, containsControls = true) ?: usual)
        onGone()
    }
    Surface(
        Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(6.dp),
        shape = ROUND,
        color = MaterialTheme.colorScheme.surfaceContainerHighest,
        shadowElevation = 4.dp,
    ) {
        Row(Modifier.padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                stringResource(if (sticker.isGif) R.string.sticker_gif_deleted else R.string.sticker_deleted),
                Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite },
            )
            TextButton(onUndo, Modifier.heightIn(min = 48.dp)) { Text(stringResource(R.string.sticker_undo)) }
        }
    }
}

@Composable
private fun Nothing(gifs: Boolean, onAdd: () -> Unit) {
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp, vertical = 12.dp),
        Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        // First, as very large text would push it out of sight.
        FilledTonalButton(onAdd, Modifier.heightIn(min = 48.dp)) {
            Text(stringResource(if (gifs) R.string.sticker_add_gifs else R.string.sticker_add))
        }
        Text(
            stringResource(if (gifs) R.string.sticker_no_gifs else R.string.sticker_none),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}
