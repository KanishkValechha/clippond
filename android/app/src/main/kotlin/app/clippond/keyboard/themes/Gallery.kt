package app.clippond.keyboard.themes

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.keyboard.look.Colors
import app.clippond.keyboard.look.colorsFor
import app.clippond.keyboard.settings.ChoiceChip
import app.clippond.keyboard.settings.KeyboardPage
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.settings.PageActions
import app.clippond.keyboard.settings.Theme
import app.clippond.keyboard.settings.ThemeGroup
import app.clippond.keyboard.settings.Version
import app.clippond.ui.Heading
import app.clippond.ui.MainButton

/** All themes as small keyboards. What is made here starts as a copy, so none of ours is ever lost. */
@Composable
fun ColumnScope.ThemeGallery(now: KeyboardSettings, act: PageActions) {
    val context = LocalContext.current
    val current = colorsFor(context, now)
    val newName = stringResource(R.string.theme_new_name)
    LazyVerticalGrid(
        GridCells.Adaptive(150.dp),
        Modifier.weight(1f).fillMaxWidth(),
        contentPadding = PaddingValues(bottom = 16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (now.ownThemes.isNotEmpty()) heading(R.string.theme_group_own)
        items(now.ownThemes, { it.number }) { own ->
            ThemeCard(own.name, own.colors, own.colors, now.keyBorders, own.number == now.ownTheme) { act.change { copy(ownTheme = own.number) } }
        }
        fun ours(themes: List<Theme>) = items(themes, { it.name }) { theme ->
            val shown = now.copy(theme = theme, ownTheme = null)
            val (day, night) = listOf(false, true).map { colorsFor(context, shown, it) }
            ThemeCard(stringResource(theme.label), day, night, now.keyBorders, now.ownTheme == null && theme == now.theme) {
                act.change { copy(theme = theme, ownTheme = null) }
            }
        }
        Theme.entries.groupBy { it.group }.forEach { (group, themes) ->
            heading(group.title)
            if (group == ThemeGroup.COLOURS) {
                item("versions", span = { GridItemSpan(maxLineSpan) }) { Versions(now.version) { act.change { copy(version = it) } } }
            }
            ours(themes)
        }
    }
    Box(Modifier.padding(vertical = 12.dp)) {
        if (now.own != null) {
            MainButton(stringResource(R.string.theme_edit)) { act.open(KeyboardPage.EDIT_THEME) }
        } else {
            MainButton(stringResource(R.string.theme_customise, stringResource(now.theme.label))) {
                act.change { withNewTheme(newName, current) }
                act.open(KeyboardPage.EDIT_THEME)
            }
        }
    }
}

private fun LazyGridScope.heading(text: Int) =
    item(text, span = { GridItemSpan(maxLineSpan) }) { Box(Modifier.padding(top = 8.dp)) { Heading(stringResource(text)) } }

@Composable
private fun Versions(chosen: Version, onChoose: (Version) -> Unit) {
    FlowRow(Modifier.selectableGroup(), Arrangement.spacedBy(8.dp)) {
        Version.entries.forEach { version ->
            ChoiceChip(stringResource(version.label), version == chosen) { onChoose(version) }
        }
    }
}

private val ThemeGroup.title get() = when (this) {
    ThemeGroup.EVERYDAY -> R.string.theme_group_everyday
    ThemeGroup.COLOURS -> R.string.theme_group_colours
    ThemeGroup.GRADIENTS -> R.string.theme_group_gradients
    ThemeGroup.SPECIAL -> R.string.theme_group_special
}

private val Version.label get() = when (this) {
    Version.AS_PHONE -> R.string.theme_as_phone
    Version.LIGHT -> R.string.theme_always_light
    Version.DARK -> R.string.theme_always_dark
}

@Composable
private fun ThemeCard(
    name: String, day: Colors, night: Colors, keyBorders: Boolean, chosen: Boolean, onChoose: () -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    Column(
        Modifier.clip(RoundedCornerShape(18.dp)).selectable(chosen, role = Role.RadioButton, onClick = onChoose),
    ) {
        val edge = if (chosen) Modifier.border(3.dp, scheme.primary, RoundedCornerShape(18.dp)) else Modifier
        Box(edge.padding(5.dp)) {
            SmallKeyboard(
                day,
                night,
                keyBorders,
                Modifier.clip(RoundedCornerShape(13.dp)).border(1.dp, scheme.outlineVariant, RoundedCornerShape(13.dp)),
            )
        }
        Row(
            Modifier.fillMaxWidth().heightIn(min = 32.dp).padding(horizontal = 8.dp),
            Arrangement.spacedBy(4.dp),
            Alignment.CenterVertically,
        ) {
            Text(
                name, Modifier.weight(1f, fill = false), maxLines = 1, overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.bodyMedium,
            )
            if (chosen) Icon(painterResource(R.drawable.ic_set_chosen), null, Modifier.size(18.dp), scheme.primary)
        }
    }
}
