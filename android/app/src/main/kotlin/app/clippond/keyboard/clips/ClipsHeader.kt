package app.clippond.keyboard.clips

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.keyboard.panel.PanelSearch
import app.clippond.ui.IconAction

/** `clear` is null if there is nothing to clear. */
@Composable
internal fun ClipsHeader(chosen: Filter, choose: (Filter) -> Unit, search: () -> Unit, clear: (() -> Unit)?) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        IconAction(R.drawable.ic_clip_search, R.string.clips_search, search)
        Row(
            Modifier.weight(1f).horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Filter.entries.forEach { FilterButton(it, it == chosen) { choose(it) } }
        }
        if (clear != null) IconAction(R.drawable.ic_clip_clear, R.string.clips_clear, clear)
    }
}

@Composable
private fun FilterButton(filter: Filter, chosen: Boolean, choose: () -> Unit) {
    val name = when (filter) {
        Filter.ALL -> R.string.clips_all
        Filter.TEXT -> R.string.clips_text
        Filter.LINKS -> R.string.clips_links
        Filter.IMAGES -> R.string.clips_images
        Filter.PINNED -> R.string.clips_pinned
    }
    val colors = MaterialTheme.colorScheme
    FilterChip(
        chosen,
        choose,
        label = { Text(stringResource(name), maxLines = 1) },
        colors = FilterChipDefaults.filterChipColors(
            containerColor = colors.surfaceContainer,
            labelColor = colors.onSurface,
            selectedContainerColor = colors.primary,
            selectedLabelColor = colors.onPrimary,
        ),
        border = null,
    )
}

/** Shows what the keys type. It is no text field, as the app's own one keeps the focus. */
@Composable
internal fun SearchLine(search: PanelSearch) {
    val colors = MaterialTheme.colorScheme
    Row(Modifier.fillMaxWidth().padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(painterResource(R.drawable.ic_clip_search), null, Modifier.size(20.dp), colors.onSurfaceVariant)
        Row(
            Modifier.weight(1f).padding(start = 10.dp).semantics { liveRegion = LiveRegionMode.Polite },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (search.text.isNotEmpty()) {
                Text(
                    search.text,
                    Modifier.weight(1f, fill = false),
                    maxLines = 1,
                    // The end is what was typed last.
                    overflow = TextOverflow.StartEllipsis,
                )
            }
            Box(Modifier.padding(horizontal = 1.dp).width(2.dp).height(20.dp).background(colors.primary))
            if (search.text.isEmpty()) {
                Text(stringResource(R.string.clips_search), color = colors.onSurfaceVariant, maxLines = 1)
            }
        }
        IconAction(R.drawable.ic_clip_close, R.string.clips_stop_search, search::stop)
    }
}
