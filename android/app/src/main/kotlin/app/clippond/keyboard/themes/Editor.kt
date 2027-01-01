package app.clippond.keyboard.themes

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.keyboard.look.Colors
import app.clippond.keyboard.look.readable
import app.clippond.keyboard.look.recoloured
import app.clippond.keyboard.look.surprise
import app.clippond.keyboard.settings.Accent
import app.clippond.keyboard.settings.ChoiceChip
import app.clippond.keyboard.settings.EraseRow
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.settings.PageActions
import app.clippond.keyboard.settings.Preview
import app.clippond.keyboard.settings.Scrolling
import app.clippond.keyboard.settings.SettingRow
import app.clippond.keyboard.settings.SettingsFrame
import app.clippond.keyboard.settings.TryIt
import app.clippond.keyboard.settings.label
import app.clippond.ui.Card
import app.clippond.ui.Heading
import app.clippond.ui.IconAction
import app.clippond.ui.Quiet
import app.clippond.ui.SmallButton

/** Changes the theme in use. A tap on the keyboard above leads to what was tapped. */
@Composable
fun ThemeEditor(saved: KeyboardSettings, inUse: Boolean, act: PageActions, onBack: () -> Unit) {
    // Once it is deleted, this page still shows it while sliding out.
    val own = remember { saved.own } ?: return
    val draft = rememberDraft(own) { theme -> act.change { save(theme) } }
    val now = saved.copy(ownThemes = listOf(draft.theme), ownTheme = draft.theme.number)
    val change = { how: Colors.() -> Colors -> draft.change { copy(colors = colors.how()) } }
    var part by rememberSaveable { mutableStateOf(Part.ALL) }

    SettingsFrame(
        draft.theme.name.ifBlank { stringResource(R.string.theme_new_name) },
        onBack,
        actions = {
            IconButton(draft::undo, enabled = draft.canUndo) {
                Icon(painterResource(R.drawable.ic_tool_undo), stringResource(R.string.edit_undo))
            }
            IconAction(R.drawable.ic_tool_dice, R.string.theme_surprise) { change { surprise() } }
        },
    ) {
        Preview { act.preview(now) { part = it } }
        Parts(part) { part = it }
        Scrolling {
            if (part == Part.ALL) {
                All(draft, change, inUse) {
                    onBack()
                    act.change { withoutOwn() }
                }
            } else {
                Colours(part, draft.theme.colors, change)
                if (part.settings.isNotEmpty()) Card {
                    part.settings.forEachIndexed { i, setting ->
                        if (i > 0) HorizontalDivider()
                        SettingRow(setting, now, act) { how -> draft.change { checkNotNull(now.how().own) } }
                    }
                }
            }
        }
        // Not above the sliders, as they would move away under the finger.
        val colors = draft.theme.colors
        if (colors.readable(letters = 4.5, rest = 3.0) != colors) {
            Box(Modifier.padding(vertical = 8.dp)) { HardToRead { change { readable() } } }
        }
    }
}

@Composable
private fun Parts(chosen: Part, onChoose: (Part) -> Unit) {
    val list = rememberLazyListState()
    LaunchedEffect(chosen) { list.animateScrollToItem((chosen.ordinal - 1).coerceAtLeast(0)) }
    LazyRow(
        Modifier.fillMaxWidth().padding(bottom = 8.dp).selectableGroup(), list,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        items(Part.entries) { part ->
            ChoiceChip(stringResource(part.title), part == chosen) { onChoose(part) }
        }
    }
}

/** For those who want a nice theme and no work. */
@Composable
private fun All(draft: Draft, change: (Colors.() -> Colors) -> Unit, inUse: Boolean, onDelete: () -> Unit) {
    Card {
        Column(Modifier.padding(16.dp), Arrangement.spacedBy(4.dp)) {
            Text(stringResource(R.string.theme_one_colour))
            Quiet(stringResource(R.string.theme_one_colour_note))
            for (dark in listOf(true, false)) Row {
                Accent.entries.forEach { accent ->
                    val colors = remember(accent, dark) { SAMPLE.recoloured(accent, dark) }
                    val name = stringResource(
                        if (dark) R.string.theme_dark_of else R.string.theme_light_of, stringResource(accent.label),
                    )
                    TwoColours(colors, name, Modifier.weight(1f)) { change { recoloured(accent, dark) } }
                }
            }
        }
    }
    OutlinedTextField(
        draft.theme.name,
        { new -> draft.change { copy(name = new.take(MOST_LETTERS)) } },
        Modifier.fillMaxWidth(),
        label = { Text(stringResource(R.string.theme_name)) },
        singleLine = true,
    )
    TryIt(inUse)
    Card {
        EraseRow(R.string.theme_delete, R.string.theme_delete_question, R.string.theme_delete_text, onDelete)
    }
}

/** The background on one side and the accent on the other. */
@Composable
private fun TwoColours(colors: Colors, name: String, modifier: Modifier, onChoose: () -> Unit) {
    Box(
        modifier
            .height(48.dp)
            .clip(CircleShape)
            .clickable(role = Role.Button, onClick = onChoose)
            .semantics { contentDescription = name },
        Alignment.Center,
    ) {
        val halves = Brush.linearGradient(
            0.5f to Color(colors.background), 0.5f to Color(colors.accent),
        )
        Box(Modifier.size(34.dp).background(MaterialTheme.colorScheme.outlineVariant, CircleShape).padding(1.dp).background(halves, CircleShape))
    }
}

@Composable
private fun Colours(part: Part, colors: Colors, change: (Colors.() -> Colors) -> Unit) {
    // The second one of a background that doesn't fade isn't seen, and neither is an outline of no width.
    val shown = part.colours.filterNot {
        part == Part.BACKGROUND && it !== part.colours.first() && colors.lower == colors.background ||
            part == Part.SHAPE && colors.style.outline == 0
    }
    if (shown.isEmpty()) return
    var chosen by rememberSaveable(part) { mutableIntStateOf(0) }
    val colour = shown[chosen.coerceAtMost(shown.lastIndex)]
    Card {
        if (shown.size > 1) {
            ColourTabs(shown.map { stringResource(it.name) to it.get(colors) }, shown.indexOf(colour)) { chosen = it }
        } else {
            Box(Modifier.padding(start = 16.dp, top = 16.dp, end = 16.dp, bottom = 8.dp)) { Heading(stringResource(colour.name)) }
        }
        ColourPicker(colour.get(colors), colour.seeThrough, colors.used()) { new -> change { colour.set(this, new) } }
        Box(Modifier.height(16.dp))
    }
}

@Composable
private fun HardToRead(onFix: () -> Unit) {
    Card {
        Row(Modifier.padding(16.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Text(stringResource(R.string.theme_hard_to_read), Modifier.weight(1f))
            SmallButton(stringResource(R.string.theme_fix), onClick = onFix)
        }
    }
}

/** What somebody may want again in another place. */
private fun Colors.used() = listOf(accent, ink, background, key, other, lower, quiet, pressed)
    .map { it or (0xFF shl 24) }.distinct()

private val SAMPLE = Colors(0, 0, 0, 0, 0, 0, 0, 0)
private const val MOST_LETTERS = 24
