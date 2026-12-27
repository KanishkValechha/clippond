package app.clippond.keyboard.emoji

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.round
import app.clippond.R
import app.clippond.keyboard.keys.Language
import app.clippond.keyboard.panel.PanelSearch
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.stickers.Sticker
import app.clippond.keyboard.stickers.StickerActions
import app.clippond.keyboard.stickers.StickerPage
import kotlinx.coroutines.launch

enum class EmojiPage { EMOJI, FACES, STICKERS, GIFS }

@Immutable
class EmojiActions(
    /** An emoji or a text face goes into the app. */
    val type: (String) -> Unit,
    /** Deletes one character. It is called again and again while the key is held. */
    val delete: () -> Unit,
    /** Shows the letters again. */
    val back: () -> Unit,
)

/**
 * Everything to pick that isn't a letter, in place of the keys. It fills the room it
 * gets, which can be very little while something is searched.
 */
@Composable
fun EmojiPanel(
    book: EmojiBook?,
    history: EmojiHistory,
    stickers: List<Sticker>,
    search: PanelSearch,
    settings: KeyboardSettings,
    /** In a private field or mode, where nothing used before is shown and nothing is kept. */
    private: Boolean,
    actions: EmojiActions,
    stickerActions: StickerActions,
    modifier: Modifier = Modifier,
    start: EmojiPage = EmojiPage.EMOJI,
) {
    var page by remember(start) { mutableStateOf(start) }
    var held by remember { mutableStateOf<Held?>(null) }
    val language = remember { EmojiFinder.spoken() }
    val form = { emoji: Emoji -> if (private) emoji.inTone(settings.skinTone) else history.formOf(emoji, settings.skinTone) }
    // They keep their places while the panel is open, or the finger would hit another one.
    val recents = remember(private, history.isLoaded) { if (private) emptyList() else history.recents }
    val type = { text: String ->
        actions.type(text)
        if (!private) history.used(text)
    }
    val cell = 48.dp * (settings.emojiSize / 100f).coerceAtLeast(1f)
    val pen = rememberPen(30.dp * (settings.emojiSize / 100f))
    val places = remember { Places() }
    val keys = remember(book, pen, cell, settings.vibration, private, actions) {
        EmojiKeys(
            book,
            pen,
            cell,
            settings.vibration,
            name = { book?.name(it, language) ?: it },
            onTap = type,
            onHold = { text, place -> held = book?.find(text)?.let { Held(it, text, places.inPanel(place)) } },
            onPlaced = { places.grid = it },
        )
    }

    BoxWithConstraints(modifier.onPlaced { places.panel = it }) {
        val sections = remember(book, recents, private, settings.skinTone, history.tones, maxWidth, cell) {
            val columns = ((maxWidth - 8.dp) / cell).toInt().coerceAtLeast(1)
            val drawable = if (book == null) emptyList() else recents.filter { book.find(it) != null }
            sectionsOf(drawable.take(columns * ROWS_OF_RECENTS), book, form)
        }
        val grid = rememberLazyGridState()
        if (search.active) {
            val found = remember(search.text, book) {
                if (search.text.isBlank()) {
                    sections.firstOrNull()?.emoji.orEmpty()
                } else {
                    book?.search(search.text, settings.languages.withEnglish()).orEmpty().map(form)
                }
            }
            Box(Modifier.fillMaxSize()) { EmojiSearch(search, found, keys) }
        } else {
            val wide = maxWidth >= 600.dp
            Column(Modifier.fillMaxSize()) {
                if (!wide && page == EmojiPage.EMOJI) {
                    Row(Modifier.fillMaxWidth()) { Groups(sections, grid, search) }
                }
                Box(Modifier.weight(1f).fillMaxWidth()) {
                    when (page) {
                        EmojiPage.EMOJI -> EmojiGrid(sections, keys, grid)
                        EmojiPage.FACES -> FacesPage(actions.type)
                        EmojiPage.STICKERS, EmojiPage.GIFS ->
                            StickerPage(stickers, page == EmojiPage.GIFS, stickerActions)
                    }
                }
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    LettersKey(actions.back, if (wide) Modifier else Modifier.weight(1f))
                    if (wide) {
                        if (page == EmojiPage.EMOJI) Groups(sections, grid, search) else Spacer(Modifier.weight(1f))
                    }
                    for (other in EmojiPage.entries) {
                        PageTab(other, other == page, if (wide) Modifier else Modifier.weight(1f)) { page = other }
                    }
                    RepeatKey(
                        R.drawable.ic_emoji_delete,
                        stringResource(R.string.emoji_delete),
                        if (wide) Modifier else Modifier.weight(1f),
                        actions.delete,
                    )
                }
            }
        }
        held?.let { (emoji, text, place) ->
            ToneChooser(emoji, text, place, keys.pen, keys.name, { held = null }) { chosen ->
                held = null
                if (!private) history.chose(emoji, chosen)
                type(chosen)
            }
        }
    }
}

private data class Held(val emoji: Emoji, val text: String, val place: IntRect)

private class Places {
    var panel: LayoutCoordinates? = null
    var grid: LayoutCoordinates? = null

    fun inPanel(place: IntRect): IntRect {
        val (panel, grid) = (panel ?: return place) to (grid ?: return place)
        if (!panel.isAttached || !grid.isAttached) return place
        return place.translate(panel.localPositionOf(grid).round())
    }
}

private const val ROWS_OF_RECENTS = 3

private fun List<Language>.withEnglish() = (this + Language.ENGLISH).distinct()

/** The search, and a tab for each group that is lit while its emoji are on the screen. */
@Composable
private fun RowScope.Groups(sections: List<Section>, grid: LazyGridState, search: PanelSearch) {
    val scope = rememberCoroutineScope()
    val row = rememberLazyListState()
    val current by remember(sections) {
        derivedStateOf { sections.indexOfLast { it.start <= grid.firstVisibleItemIndex }.coerceAtLeast(0) }
    }
    LaunchedEffect(current) {
        val seen = row.layoutInfo.visibleItemsInfo
        val whole = seen.any { it.index == current && it.offset >= 0 && it.offset + it.size <= row.layoutInfo.viewportEndOffset }
        if (!whole) row.animateScrollToItem((current - 2).coerceAtLeast(0))
    }
    val colourful = rememberPen(20.dp)
    val grey = rememberPen(20.dp, grey = true)
    IconKey(R.drawable.ic_emoji_search, stringResource(R.string.emoji_search)) { search.start() }
    LazyRow(Modifier.weight(1f), row) {
        items(sections.size) { i ->
            val section = sections[i]
            TabKey(stringResource(section.title), i == current, { scope.launch { grid.scrollToItem(section.start) } }) {
                if (section.group == null) {
                    PageIcon(R.drawable.ic_emoji_recent, i == current)
                } else {
                    val pen = if (i == current) colourful else grey
                    Spacer(Modifier.matchParentSize().drawBehind { pen.draw(this, section.group.icon) })
                }
            }
        }
    }
}

@Composable
internal fun LettersKey(onClick: () -> Unit, modifier: Modifier) {
    val label = stringResource(R.string.emoji_letters)
    PanelKey(label, modifier, onClick) { Label("ABC", false) }
}

@Composable
private fun PageTab(page: EmojiPage, selected: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val name = when (page) {
        EmojiPage.EMOJI -> R.string.emoji_page
        EmojiPage.FACES -> R.string.emoji_faces
        EmojiPage.STICKERS -> R.string.emoji_stickers
        EmojiPage.GIFS -> R.string.emoji_gifs
    }
    TabKey(stringResource(name), selected, onClick, modifier) {
        when (page) {
            EmojiPage.EMOJI -> PageIcon(R.drawable.ic_emoji_smile, selected)
            EmojiPage.FACES -> Label(";-)", selected)
            EmojiPage.STICKERS -> PageIcon(R.drawable.ic_sticker_page, selected)
            EmojiPage.GIFS -> Label("GIF", selected)
        }
    }
}

@Composable
private fun PageIcon(icon: Int, selected: Boolean) = Icon(painterResource(icon), null, tint = ink(selected))

/** As large as an icon, however large other text is. */
@Composable
private fun Label(text: String, selected: Boolean) {
    val size = with(LocalDensity.current) { 14.dp.toSp() }
    Text(text, color = ink(selected), fontSize = size, fontWeight = FontWeight.Bold, maxLines = 1, softWrap = false)
}

@Composable
private fun ink(selected: Boolean) =
    if (selected) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant
