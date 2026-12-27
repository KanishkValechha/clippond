package app.clippond.pairing

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.keyboard.setup.KeyboardOffer
import app.clippond.keyboard.setup.OfferCard
import app.clippond.rust.Device
import app.clippond.rust.DeviceState
import app.clippond.rust.View
import app.clippond.rust.Way
import app.clippond.setup.AddTile
import app.clippond.setup.Permissions
import app.clippond.sync.Arrival
import app.clippond.ui.Card
import app.clippond.ui.Heading
import app.clippond.ui.LocalStateColors
import app.clippond.ui.MainButton
import app.clippond.ui.Page
import app.clippond.ui.Quiet
import app.clippond.ui.SecondButton
import app.clippond.ui.Words
import app.clippond.ui.words
import kotlinx.coroutines.flow.SharedFlow

/** The first clip is the proof that it works, so this waits for one. */
@Composable
fun PairedScreen(
    view: View,
    id: String,
    arrivals: SharedFlow<Arrival>,
    keyboard: KeyboardOffer,
    onKeyboard: () -> Unit,
    onResume: () -> Unit,
    onDone: () -> Unit,
) {
    var worked by rememberSaveable { mutableStateOf<Way?>(null) }
    LaunchedEffect(id) {
        arrivals.collect { if (it.device == id && worked == null) worked = it.way }
    }
    val device = view.devices.find { it.id == id }
    val name = Words.quoted(device?.name.orEmpty())
    Page(stringResource(R.string.paired_with, name)) {
        FirstClip(view.paused, device, worked)
        if (view.paused) SecondButton(stringResource(R.string.resume), onClick = onResume)
        Heading(stringResource(R.string.to_send))
        OfferCard(keyboard, onKeyboard, onDismiss = null)
        Quiet(stringResource(R.string.to_send_text))
        AddTile()
        Permissions()
        MainButton(stringResource(R.string.done), onClick = onDone)
    }
}

@Composable
private fun FirstClip(paused: Boolean, device: Device?, worked: Way?) {
    val name = device?.name.orEmpty()
    val there = device?.state == DeviceState.CONNECTED || device?.state == DeviceState.CHECKING
    val text = when {
        worked != null -> words().itWorks(name, worked)
        paused -> stringResource(R.string.first_paused)
        there && device.paused -> stringResource(R.string.first_paused_there, Words.quoted(name))
        there -> stringResource(R.string.copy_on_computer, Words.quoted(name))
        else -> stringResource(R.string.waiting_for, Words.quoted(name))
    }
    Card {
        Row(
            Modifier
                .padding(16.dp)
                .semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            Icon(
                painterResource(if (worked != null) R.drawable.ic_done else R.drawable.ic_waiting),
                contentDescription = null,
                tint = if (worked != null) LocalStateColors.current.good else MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Text(text, style = MaterialTheme.typography.bodyLarge)
        }
    }
}
