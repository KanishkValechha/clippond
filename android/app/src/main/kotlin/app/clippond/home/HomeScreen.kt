package app.clippond.home

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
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
import app.clippond.keyboard.setup.KeyboardOffer
import app.clippond.keyboard.setup.OfferCard
import app.clippond.rust.View
import app.clippond.sync.Arrival
import app.clippond.ui.Card
import app.clippond.ui.Changing
import app.clippond.ui.Heading
import app.clippond.ui.IconAction
import app.clippond.ui.MainButton
import app.clippond.ui.Page
import app.clippond.ui.PageGap
import app.clippond.ui.Quiet
import app.clippond.ui.SecondButton
import app.clippond.ui.words
import kotlinx.coroutines.flow.Flow

class HomeActions(
    val scan: () -> Unit,
    val enterCode: () -> Unit,
    val settings: () -> Unit,
    val sendClipboard: () -> Unit,
    val setPaused: (Boolean) -> Unit,
    val getLastClip: (String) -> Unit,
    val remove: (device: String, andIntroduced: Boolean) -> Unit,
    val dismiss: (ULong) -> Unit,
    /** With the card that was tapped. By then there may be nothing to offer any more. */
    val acceptKeyboard: (KeyboardOffer) -> Unit,
    val dismissKeyboard: (KeyboardOffer) -> Unit,
)

@Composable
fun HomeScreen(
    view: View,
    keyboard: KeyboardOffer,
    arrivals: Flow<Arrival>,
    actions: HomeActions,
    /** In a `Changing`, as it comes and goes. */
    updates: @Composable () -> Unit = {},
) {
    Page(
        title = stringResource(R.string.app_name),
        action = { IconAction(R.drawable.ic_settings, R.string.settings, actions.settings) },
    ) {
        val news = @Composable {
            Changing(view.notices, { all -> all.map { it.id } }) { Notices(it, actions.dismiss) }
            updates()
        }
        if (view.devices.isEmpty()) {
            Column {
                news()
                Column(verticalArrangement = PageGap) { Welcome(actions) }
            }
            if (view.paused) SyncSwitch(on = false) { actions.setPaused(!it) }
        } else {
            Text(
                words().summary(view),
                Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyLarge,
            )
            Column {
                news()
                Column(verticalArrangement = PageGap) {
                    if (view.port == null) Quiet(stringResource(R.string.no_port))
                    Devices(view, arrivals, actions)
                }
            }
            Column {
                Changing(keyboard, { it }) { card ->
                    OfferCard(card, { actions.acceptKeyboard(card) }, { actions.dismissKeyboard(card) })
                }
                Column(verticalArrangement = PageGap) {
                    LastCopied(view)
                    MainButton(stringResource(R.string.send_clipboard), !view.paused, actions.sendClipboard)
                }
            }
            SecondButton(stringResource(R.string.pair_another), onClick = actions.scan)
            SyncSwitch(!view.paused) { actions.setPaused(!it) }
        }
    }
}

@Composable
private fun Welcome(actions: HomeActions) {
    Text(stringResource(R.string.welcome_title), style = MaterialTheme.typography.headlineSmall)
    Text(
        stringResource(R.string.welcome_text),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyLarge,
    )
    MainButton(stringResource(R.string.scan_code), onClick = actions.scan)
    SecondButton(stringResource(R.string.enter_code), onClick = actions.enterCode)
}

@Composable
private fun LastCopied(view: View) {
    val last = view.last ?: return
    val words = words()
    Column(Modifier.semantics(mergeDescendants = true) {}, Arrangement.spacedBy(4.dp)) {
        Heading(stringResource(R.string.last_copied))
        last.preview?.let { Text(it, maxLines = 2, style = MaterialTheme.typography.bodyLarge) }
        Quiet("${words.clipKind(last)} · ${words.clipStatus(last, view)}")
    }
}

@Composable
private fun SyncSwitch(on: Boolean, onChange: (Boolean) -> Unit) {
    HorizontalDivider()
    Row(
        Modifier
            .fillMaxWidth()
            .toggleable(on, role = Role.Switch, onValueChange = onChange)
            .padding(vertical = 8.dp),
        Arrangement.SpaceBetween,
        Alignment.CenterVertically,
    ) {
        Text(stringResource(R.string.sync), style = MaterialTheme.typography.bodyLarge)
        Switch(on, onCheckedChange = null)
    }
}

@Composable
private fun Devices(view: View, arrivals: Flow<Arrival>, actions: HomeActions) {
    Card {
        view.devices.forEachIndexed { i, device ->
            if (i > 0) HorizontalDivider()
            DeviceRow(device, view, arrivals, actions)
        }
    }
}
