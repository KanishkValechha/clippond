package app.clippond.keyboard.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.ui.Card
import app.clippond.ui.Heading
import app.clippond.ui.Quiet
import kotlin.math.roundToInt

@Composable
fun GroupCard(group: Group, now: KeyboardSettings, act: PageActions) {
    group.heading?.let { Heading(stringResource(it)) }
    Card {
        group.settings.forEachIndexed { i, setting ->
            if (i > 0) HorizontalDivider()
            SettingRow(setting, now, act)
        }
    }
}

@Composable
fun SettingRow(setting: Setting, now: KeyboardSettings, act: PageActions, change: Change = act.change) {
    when (setting) {
        is Toggle -> ToggleRow(setting, now, change)
        is Slide -> SlideRow(setting, now, change)
        is Choice<*> -> ChoiceRow(setting, now, change)
        is Own -> setting.content(now, act)
    }
}

@Composable
private fun ToggleRow(setting: Toggle, now: KeyboardSettings, change: Change) {
    val on = setting.get(now)
    val works = setting.works(now)
    Row(
        Modifier
            .fillMaxWidth()
            .toggleable(on, works, Role.Switch) { change { setting.set(this, it) } }
            .padding(16.dp),
        Arrangement.spacedBy(16.dp),
        Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f).greyedUnless(works)) { NameAndNote(setting) }
        Switch(on, onCheckedChange = null, enabled = works)
    }
}

@Composable
private fun SlideRow(setting: Slide, now: KeyboardSettings, change: Change) {
    val at = setting.get(now)
    val works = setting.works(now)
    val range = setting.range
    val value = when {
        at == range.first && setting.lowest != null -> stringResource(setting.lowest)
        else -> stringResource(setting.measure.format, at)
    }
    val name = stringResource(setting.name)
    Column(Modifier.padding(start = 16.dp, top = 16.dp, end = 16.dp, bottom = 4.dp).greyedUnless(works)) {
        NameAndNote(setting, value)
        Slider(
            at.toFloat(),
            { new -> change { setting.set(this, (new / setting.step).roundToInt() * setting.step) } },
            Modifier.semantics {
                contentDescription = name
                stateDescription = value
            },
            enabled = works,
            valueRange = range.first.toFloat()..range.last.toFloat(),
            steps = (range.last - range.first) / setting.step - 1,
            colors = SliderDefaults.colors(
                activeTickColor = Color.Transparent,
                inactiveTickColor = Color.Transparent,
                disabledActiveTickColor = Color.Transparent,
                disabledInactiveTickColor = Color.Transparent,
                inactiveTrackColor = MaterialTheme.colorScheme.outlineVariant,
            ),
        )
    }
}

@Composable
private fun <T> ChoiceRow(setting: Choice<T>, now: KeyboardSettings, change: Change) {
    val chosen = setting.get(now)
    val works = setting.works(now)
    val dark = MaterialTheme.colorScheme.surface.luminance() < 0.5f
    val choose = { option: T -> change { setting.set(this, option) } }
    Column(
        Modifier.fillMaxWidth().padding(16.dp).greyedUnless(works),
        Arrangement.spacedBy(8.dp),
    ) {
        // Patches of colour don't say their name.
        Column { NameAndNote(setting, if (setting.colour != null) stringResource(setting.label(chosen)) else null) }
        // There is room around a patch already.
        FlowRow(Modifier.selectableGroup(), Arrangement.spacedBy(if (setting.colour != null) 0.dp else 8.dp)) {
            setting.options.forEach { option ->
                val label = stringResource(setting.label(option))
                if (setting.colour != null) {
                    Patch(setting.colour(option, dark), label, option == chosen, works) { choose(option) }
                } else {
                    ChoiceChip(label, option == chosen, works) { choose(option) }
                }
            }
        }
    }
}

/** One of several, of which only one can be chosen. */
@Composable
fun ChoiceChip(label: String, chosen: Boolean, works: Boolean = true, onChoose: () -> Unit) = FilterChip(
    chosen,
    onChoose,
    { Text(label) },
    Modifier.semantics { role = Role.RadioButton },
    works,
    colors = FilterChipDefaults.filterChipColors(
        selectedContainerColor = MaterialTheme.colorScheme.primary,
        selectedLabelColor = MaterialTheme.colorScheme.onPrimary,
    ),
)

@Composable
private fun Patch(colour: Color, name: String, chosen: Boolean, works: Boolean, onChoose: () -> Unit) {
    Box(
        Modifier
            .size(48.dp)
            .clip(CircleShape)
            .selectable(chosen, works, Role.RadioButton, onClick = onChoose)
            .semantics { contentDescription = name },
        Alignment.Center,
    ) {
        Box(Modifier.size(36.dp).background(colour, CircleShape), Alignment.Center) {
            if (chosen) {
                val onColour = if (colour.luminance() > 0.4f) Color.Black else Color.White
                Icon(painterResource(R.drawable.ic_set_chosen), null, tint = onColour)
            }
        }
    }
}

/** The value, if there is one, goes on the line of the name, or below it if there is no room. */
@Composable
private fun NameAndNote(setting: Setting, value: String? = null) {
    FlowRow(
        Modifier.fillMaxWidth(),
        Arrangement.SpaceBetween,
        itemVerticalAlignment = Alignment.CenterVertically,
    ) {
        Text(stringResource(setting.name))
        // The slider and the colours say it to TalkBack.
        value?.let { Quiet(it, Modifier.clearAndSetSemantics {}) }
    }
    setting.note?.let { Quiet(stringResource(it)) }
}

/** Leads to another page, or does what the icon at the end shows. */
@Composable
fun PageRow(
    title: String,
    note: String?,
    icon: Int? = null,
    end: Int = R.drawable.ic_set_open,
    onClick: () -> Unit,
) {
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .heightIn(min = 56.dp)
            .padding(horizontal = 16.dp, vertical = 12.dp),
        Arrangement.spacedBy(16.dp),
        Alignment.CenterVertically,
    ) {
        icon?.let { Icon(painterResource(it), null, tint = MaterialTheme.colorScheme.onSurfaceVariant) }
        Column(Modifier.weight(1f)) {
            Text(title)
            note?.let { Quiet(it) }
        }
        Icon(painterResource(end), null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
fun PageLink(page: KeyboardPage, note: Int?, act: PageActions) {
    PageRow(stringResource(page.title), note?.let { stringResource(it) }) { act.open(page) }
}

private fun Modifier.greyedUnless(works: Boolean) = if (works) this else alpha(0.45f)
