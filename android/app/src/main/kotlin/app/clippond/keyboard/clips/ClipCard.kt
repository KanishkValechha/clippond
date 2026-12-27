package app.clippond.keyboard.clips

import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.ui.words
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** A clip in the grid. A tap pastes, a swipe deletes, and a long press shows the rest in its place. */
@Composable
internal fun ClipCard(
    clip: SavedClip,
    actions: ClipsActions,
    now: Long,
    opened: Boolean,
    open: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    ClipSurface(
        clip,
        actions,
        actions.paste,
        opened,
        open,
        modifier.fillMaxWidth().swipeAway(!opened) { actions.delete(clip) },
    ) {
        Column {
            if (clip.image != null) {
                val shape = (clip.image.width / clip.image.height.toFloat()).coerceIn(0.8f, 3f)
                val size = if (opened) Modifier.height(56.dp) else Modifier.aspectRatio(shape)
                Thumbnail(clip.image, size.fillMaxWidth(), ContentScale.Crop)
            } else {
                val lines = if (!opened) 4 else if (hasLargeText()) 1 else 2
                Body(clip, lines, Modifier.padding(start = 12.dp, top = 10.dp, end = 12.dp))
            }
            if (opened) {
                BoxWithConstraints(Modifier.padding(4.dp)) {
                    // Four look best as two and two.
                    val perRow = if (clip.image == null || maxWidth < 144.dp) 2 else 3
                    Actions(clip, actions, perRow) { open(false) }
                }
            } else {
                Footer(clip, now, Modifier.padding(start = 12.dp, top = 6.dp, end = 12.dp, bottom = 8.dp))
            }
        }
    }
}

/** A clip in the one row of a search, which is as high as its place. */
@Composable
internal fun FlatClipCard(
    clip: SavedClip,
    actions: ClipsActions,
    now: Long,
    paste: (SavedClip) -> Unit,
    opened: Boolean,
    open: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    ClipSurface(clip, actions, paste, opened, open, modifier.fillMaxHeight()) {
        when {
            opened -> Box(Modifier.fillMaxSize(), Alignment.Center) {
                Actions(clip, actions, perRow = 5, labels = false) { open(false) }
            }
            clip.image != null -> Thumbnail(clip.image, Modifier.fillMaxSize(), ContentScale.Crop)
            else -> Column(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
                Body(clip, lines = 3, Modifier.weight(1f))
                if (!hasLargeText()) Footer(clip, now)
            }
        }
    }
}

@Composable
private fun ClipSurface(
    clip: SavedClip,
    actions: ClipsActions,
    paste: (SavedClip) -> Unit,
    opened: Boolean,
    open: (Boolean) -> Unit,
    modifier: Modifier,
    content: @Composable () -> Unit,
) {
    val offers = offers(clip, actions).map { offer ->
        CustomAccessibilityAction(stringResource(offer.name)) {
            offer.act(clip)
            true
        }
    }
    Surface(
        modifier.heightIn(min = 48.dp),
        RoundedCornerShape(14.dp),
        MaterialTheme.colorScheme.surfaceContainer,
    ) {
        Box(
            Modifier
                .combinedClickable(
                    onClickLabel = stringResource(if (opened) R.string.clips_less else R.string.clips_paste),
                    onLongClickLabel = stringResource(R.string.clips_more),
                    onLongClick = { open(!opened) },
                    onClick = { if (opened) open(false) else paste(clip) },
                )
                .semantics { customActions = offers },
        ) { content() }
    }
}

@Composable
private fun Body(clip: SavedClip, lines: Int, modifier: Modifier) {
    val link = clip.kind == Kind.LINK
    Text(
        // Lines without anything would only push the text out of sight.
        remember(clip.start) { clip.start.trim().replace(EMPTY_LINES, "\n") },
        modifier,
        color = if (link) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface,
        overflow = TextOverflow.Ellipsis,
        maxLines = lines,
        style = MaterialTheme.typography.bodyMedium,
    )
}

private val EMPTY_LINES = Regex("\\s*\\n\\s*\\n")

@Composable
private fun Footer(clip: SavedClip, now: Long, modifier: Modifier = Modifier) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val style = MaterialTheme.typography.labelSmall
    val device = clip.device?.ifEmpty { stringResource(R.string.clips_other_device) }
    val pinned = stringResource(R.string.clips_pinned)
    val from = device?.let { stringResource(R.string.from_device, it) }
    val whole = listOfNotNull(from, words().ago(clip.copiedAt, now), pinned.takeIf { clip.pinned }).joinToString()
    Row(
        modifier.fillMaxWidth().clearAndSetSemantics { contentDescription = whole },
        Arrangement.spacedBy(6.dp),
        Alignment.CenterVertically,
    ) {
        if (device != null) {
            Text(device, Modifier.weight(1f), quiet, overflow = TextOverflow.Ellipsis, maxLines = 1, style = style)
        }
        Text(LocalResources.current.shortAge(clip.copiedAt, now), color = quiet, maxLines = 1, style = style)
        if (clip.pinned) {
            Icon(painterResource(R.drawable.ic_clip_pinned), null, Modifier.size(14.dp), MaterialTheme.colorScheme.primary)
        }
    }
}

private class Offer(val name: Int, val short: Int, val icon: Int, val act: (SavedClip) -> Unit)

private fun offers(clip: SavedClip, actions: ClipsActions): List<Offer> {
    val pin = if (clip.pinned) R.string.clips_unpin else R.string.clips_pin
    val pinIcon = if (clip.pinned) R.drawable.ic_clip_pinned else R.drawable.ic_clip_pin
    val sticker = Offer(R.string.clips_make_sticker, R.string.clips_sticker, R.drawable.ic_clip_sticker, actions.makeSticker)
    return listOfNotNull(
        Offer(pin, pin, pinIcon, actions.pin),
        Offer(R.string.clips_copy, R.string.clips_copy, R.drawable.ic_clip_copy, actions.copy),
        Offer(R.string.clips_share, R.string.clips_share, R.drawable.ic_clip_share, actions.share),
        sticker.takeIf { clip.image != null },
        Offer(R.string.clips_delete, R.string.clips_delete, R.drawable.ic_clip_delete, actions.delete),
    )
}

/** Its words are left out where they would not fit. */
@Composable
private fun Actions(
    clip: SavedClip,
    actions: ClipsActions,
    perRow: Int,
    labels: Boolean = !hasLargeText(),
    close: () -> Unit,
) {
    Column {
        offers(clip, actions).chunked(perRow).forEach { row ->
            Row(Modifier.fillMaxWidth()) {
                row.forEach { offer ->
                    ActionButton(offer, labels, Modifier.weight(1f)) {
                        close()
                        offer.act(clip)
                    }
                }
            }
        }
    }
}

@Composable
private fun ActionButton(offer: Offer, label: Boolean, modifier: Modifier, act: () -> Unit) {
    val name = stringResource(offer.name)
    Column(
        modifier
            .clip(RoundedCornerShape(10.dp))
            .clickable(role = Role.Button, onClick = act)
            .heightIn(min = 48.dp)
            .padding(vertical = 5.dp)
            .clearAndSetSemantics { contentDescription = name },
        Arrangement.spacedBy(1.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        Icon(painterResource(offer.icon), null, Modifier.size(22.dp))
        if (label) Text(stringResource(offer.short), maxLines = 1, style = MaterialTheme.typography.labelSmall)
    }
}

@Composable
private fun hasLargeText() = LocalDensity.current.fontScale > 1.3f

@Composable
private fun Thumbnail(image: SavedImage, modifier: Modifier, scale: ContentScale) {
    var shown by remember(image.thumbnail) { mutableStateOf(thumbnails[image.thumbnail]) }
    LaunchedEffect(image.thumbnail) {
        if (shown == null) shown = withContext(Dispatchers.IO) { loadThumbnail(image.thumbnail) }
    }
    val name = stringResource(R.string.kind_image_size, image.width, image.height)
    Box(modifier.semantics { contentDescription = name }) {
        shown?.let { Image(it, null, Modifier.fillMaxSize(), contentScale = scale) }
    }
}

internal fun loadThumbnail(file: File): ImageBitmap? =
    BitmapFactory.decodeFile(file.path)?.asImageBitmap()?.also { thumbnails.put(file, it) }

/** So that scrolling back shows them at once. Emptied when the panel closes. */
internal val thumbnails = LruCache<File, ImageBitmap>(16)
