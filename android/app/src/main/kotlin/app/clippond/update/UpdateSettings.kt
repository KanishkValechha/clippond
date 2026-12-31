package app.clippond.update

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.ui.Card
import app.clippond.ui.Quiet
import app.clippond.ui.hasLargeText
import app.clippond.ui.rememberNow
import app.clippond.ui.words

/** The part of the settings that is about new versions. */
@Composable
fun UpdateSettings(view: UpdateView, actions: UpdateActions) {
    val state = view.state
    val looks = state.allowed
    Card {
        SwitchRow(R.string.update_look, R.string.update_look_text, looks, actions.allow)
        HorizontalDivider()
        AnimatedVisibility(looks) {
            Column {
                SwitchRow(R.string.update_by_itself, R.string.update_by_itself_text, state.byItself, actions.setByItself)
                HorizontalDivider()
            }
        }
        AnimatedVisibility(looks && state.byItself && !view.mayInstall) {
            Column {
                ButtonRow(stringResource(R.string.update_not_allowed_yet), R.string.allow, actions.allowInstalls)
                HorizontalDivider()
            }
        }
        // How looking stands, and a button to look now.
        val words = words().checked(view.doing, view.state.checkedMs?.toLong(), rememberNow())
        ButtonRow(words, R.string.update_check, actions.look.takeUnless { view.doing.isWork })
    }
}

/** The button goes below if the letters are large, and away if there is nothing to press. */
@Composable
private fun ButtonRow(note: String, label: Int, onClick: (() -> Unit)?) {
    val text = @Composable { modifier: Modifier ->
        Quiet(note, modifier.semantics { liveRegion = LiveRegionMode.Polite })
    }
    val button = @Composable { modifier: Modifier ->
        if (onClick != null) TextButton(onClick, modifier) { Text(stringResource(label)) }
    }
    val place = Modifier.fillMaxWidth().heightIn(min = 64.dp).padding(16.dp, 8.dp, 8.dp, 8.dp)
    if (hasLargeText()) {
        Column(place) {
            text(Modifier.padding(top = 8.dp, end = 8.dp))
            button(Modifier.align(Alignment.End))
        }
    } else {
        Row(place, Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            text(Modifier.weight(1f))
            button(Modifier)
        }
    }
}

@Composable
private fun SwitchRow(title: Int, note: Int, on: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .toggleable(on, role = Role.Switch, onValueChange = onChange)
            .padding(16.dp),
        Arrangement.spacedBy(16.dp),
        Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(stringResource(title))
            Quiet(stringResource(note))
        }
        Switch(on, onCheckedChange = null)
    }
}
