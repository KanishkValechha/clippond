package app.clippond.keyboard.clips

import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.staggeredgrid.LazyStaggeredGridState
import androidx.compose.foundation.lazy.staggeredgrid.LazyVerticalStaggeredGrid
import androidx.compose.foundation.lazy.staggeredgrid.StaggeredGridCells
import androidx.compose.foundation.lazy.staggeredgrid.StaggeredGridItemSpan
import androidx.compose.foundation.lazy.staggeredgrid.items
import androidx.compose.foundation.lazy.staggeredgrid.rememberLazyStaggeredGridState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.keyboard.panel.PanelSearch
import app.clippond.ui.MainButton
import app.clippond.ui.Quiet
import app.clippond.ui.SecondButton
import app.clippond.ui.rememberNow
import kotlinx.coroutines.delay

/** The clipboard history in place of the keys, or above them while something is searched. */
@Composable
fun ClipsPanel(model: ClipsModel, search: PanelSearch, modifier: Modifier = Modifier) {
    LaunchedEffect(model, search) { model.follow(search) }
    ClipsPanel(model.state, search, model.actions, modifier)
}

/** A window of a keyboard can't open menus or dialogs, so everything happens inside. */
@Composable
fun ClipsPanel(
    state: ClipsState,
    search: PanelSearch,
    actions: ClipsActions,
    modifier: Modifier = Modifier,
    now: Long = rememberNow(),
) {
    var clearing by remember { mutableStateOf(false) }
    Surface(modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        val clips = state.clips
        when {
            !state.unlocked -> Message(R.string.clips_locked_title, R.string.clips_locked_text)
            clearing -> ClearAll(state.pinned, close = { clearing = false }, actions.clear)
            !state.keeps && clips?.isEmpty() == true && state.filter == Filter.ALL && !search.active ->
                Message(R.string.clips_off_title, R.string.clips_off_text) {
                    MainButton(stringResource(R.string.clips_turn_on), onClick = actions.turnOn)
                }
            else -> Box {
                Column {
                    if (search.active) {
                        SearchLine(search)
                    } else {
                        val nothing = state.filter == Filter.ALL && clips.isNullOrEmpty()
                        val clear = { clearing = true }.takeUnless { nothing }
                        ClipsHeader(state.filter, actions.filter, search::start, clear)
                    }
                    when {
                        clips == null -> Unit
                        clips.isEmpty() -> Empty(state, search, actions.turnOn)
                        search.active -> Results(state, clips, actions, now) {
                            actions.paste(it)
                            search.stop()
                        }
                        else -> Clips(state, clips, actions, now)
                    }
                }
                if (state.deleted.isNotEmpty()) {
                    Deleted(state.deleted.size, actions, Modifier.align(Alignment.BottomCenter))
                }
            }
        }
    }
}

@Composable
private fun Clips(state: ClipsState, clips: List<SavedClip>, actions: ClipsActions, now: Long) {
    var opened by remember { mutableStateOf<Long?>(null) }
    val grid = rememberLazyStaggeredGridState()
    LaunchedEffect(state.filter) { grid.scrollToItem(0) }
    LaunchedEffect(opened) {
        // Once it has its new size.
        withFrameNanos {}
        opened?.let { grid.showWhole(it) }
    }
    ReadOn(state, actions.more) { grid.layoutInfo.visibleItemsInfo.lastOrNull()?.index }
    BoxWithConstraints {
        LazyVerticalStaggeredGrid(
            StaggeredGridCells.Fixed((maxWidth / 200.dp).toInt().coerceAtLeast(2)),
            state = grid,
            contentPadding = PaddingValues(start = 8.dp, end = 8.dp, bottom = 8.dp),
            verticalItemSpacing = 8.dp,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            item(key = "sync", span = StaggeredGridItemSpan.FullLine) { About(state, actions.turnOn) }
            items(
                clips,
                key = { it.id },
                contentType = { it.kind },
            ) { clip ->
                ClipCard(
                    clip,
                    actions,
                    now,
                    opened = clip.id == opened,
                    open = { opened = if (it) clip.id else null },
                    modifier = Modifier.animateItem(),
                )
            }
        }
    }
}

/** Scrolls as far as the whole card needs, but never its top out of sight. */
private suspend fun LazyStaggeredGridState.showWhole(card: Long) {
    val item = layoutInfo.visibleItemsInfo.find { it.key == card } ?: return
    val top = item.offset.y
    val below = top + item.size.height - layoutInfo.viewportEndOffset + layoutInfo.afterContentPadding
    val distance = if (top < 0) top else below.coerceIn(0, top)
    if (distance != 0) animateScrollBy(distance.toFloat())
}

/** Reads more clips before the last one comes into sight. */
@Composable
private fun ReadOn(state: ClipsState, more: () -> Unit, lastVisible: () -> Int?) {
    val known by rememberUpdatedState(state)
    LaunchedEffect(Unit) {
        snapshotFlow {
            val count = known.clips.orEmpty().size
            count.takeIf { known.hasMore && (lastVisible() ?: 0) > count - 20 }
        }.collect { if (it != null) more() }
    }
}

/** One row, as there is no room for more above the keys. */
@Composable
private fun Results(
    state: ClipsState,
    clips: List<SavedClip>,
    actions: ClipsActions,
    now: Long,
    paste: (SavedClip) -> Unit,
) {
    var opened by remember { mutableStateOf<Long?>(null) }
    val row = rememberLazyListState()
    ReadOn(state, actions.more) { row.layoutInfo.visibleItemsInfo.lastOrNull()?.index }
    LazyRow(
        state = row,
        contentPadding = PaddingValues(start = 8.dp, end = 8.dp, bottom = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        items(clips, key = { it.id }) { clip ->
            FlatClipCard(
                clip,
                actions,
                now,
                paste,
                opened = clip.id == opened,
                open = { opened = if (it) clip.id else null },
                modifier = Modifier.width(if (clip.id == opened) 264.dp else 176.dp).animateItem(),
            )
        }
    }
}

/** What happens to a copy made now. It scrolls away with the clips. */
@Composable
private fun About(state: ClipsState, turnOn: () -> Unit) {
    val style = MaterialTheme.typography.labelMedium
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    Column(Modifier.fillMaxWidth().padding(horizontal = 6.dp)) {
        Text(state.sync, color = quiet, style = style)
        when {
            !state.keeps -> Row(verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.clips_off_line), Modifier.weight(1f), quiet, style = style)
                TextButton(turnOn, Modifier.heightIn(min = 48.dp)) { Text(stringResource(R.string.clips_turn_on)) }
            }
            state.private -> Text(stringResource(R.string.clips_private), color = quiet, style = style)
        }
    }
}

@Composable
private fun Empty(state: ClipsState, search: PanelSearch, turnOn: () -> Unit) {
    if (search.active) {
        if (search.text.isNotBlank()) {
            Quiet(
                stringResource(R.string.clips_not_found),
                Modifier.padding(16.dp).semantics { liveRegion = LiveRegionMode.Polite },
            )
        }
        return
    }
    Column {
        Box(Modifier.padding(horizontal = 8.dp)) { About(state, turnOn) }
        when (state.filter) {
            Filter.ALL -> Message(R.string.clips_empty_title, R.string.clips_empty_text)
            Filter.TEXT -> Message(R.string.clips_empty_text_only)
            Filter.LINKS -> Message(R.string.clips_empty_links)
            Filter.IMAGES -> Message(R.string.clips_empty_images)
            Filter.PINNED -> Message(R.string.clips_empty_pinned, R.string.clips_empty_pinned_text)
        }
    }
}

@Composable
private fun ClearAll(pinned: Int, close: () -> Unit, clear: (keepPinned: Boolean) -> Unit) {
    Message(R.string.clips_clear_title, R.string.clips_clear_text) {
        if (pinned > 0) {
            MainButton(pluralStringResource(R.plurals.clips_clear_keep, pinned, pinned)) {
                clear(true)
                close()
            }
        }
        SecondButton(stringResource(R.string.clips_clear_everything)) {
            clear(false)
            close()
        }
        SecondButton(stringResource(R.string.cancel), close)
    }
}

/** Fills the panel, and scrolls if the letters are large. */
@Composable
private fun Message(title: Int, text: Int? = null, buttons: @Composable () -> Unit = {}) {
    Box(Modifier.fillMaxSize(), Alignment.Center) {
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 24.dp, vertical = 12.dp),
            Arrangement.spacedBy(8.dp),
            Alignment.CenterHorizontally,
        ) {
            Text(
                stringResource(title),
                Modifier.semantics { heading() },
                textAlign = TextAlign.Center,
                style = MaterialTheme.typography.titleMedium,
            )
            if (text != null) {
                Text(
                    stringResource(text),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
            buttons()
        }
    }
}

@Composable
private fun Deleted(count: Int, actions: ClipsActions, modifier: Modifier) {
    // Longer for someone who asked Android for more time.
    val time = LocalAccessibilityManager.current
        ?.calculateRecommendedTimeoutMillis(6000, containsText = true, containsControls = true) ?: 6000
    LaunchedEffect(count) {
        delay(time)
        actions.forgetDeleted()
    }
    val colors = MaterialTheme.colorScheme
    Surface(modifier.padding(8.dp), RoundedCornerShape(24.dp), colors.onSurface, colors.surface) {
        Row(Modifier.padding(start = 20.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                pluralStringResource(R.plurals.clips_deleted, count, count),
                Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                style = MaterialTheme.typography.bodyMedium,
            )
            TextButton(actions.undo, Modifier.heightIn(min = 48.dp)) {
                Text(stringResource(R.string.clips_undo), color = colors.surface, fontWeight = FontWeight.Bold)
            }
        }
    }
}
