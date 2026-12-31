package app.clippond.home

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.rust.Device
import app.clippond.rust.DeviceState
import app.clippond.rust.View
import app.clippond.rust.Way
import app.clippond.sync.Arrival
import app.clippond.ui.Quiet
import app.clippond.ui.SmallButton
import app.clippond.ui.rememberNow
import app.clippond.ui.words
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow

/** What became of "Get last clip". */
private enum class Fetch(val says: Int) {
    COMING(R.string.last_clip_coming),
    HERE(R.string.last_clip_here),
    FAILED(R.string.last_clip_failed),
}

private const val FETCHING_MS = 30_000L

/** One device. A tap shows the rest and what can be done about it. */
@Composable
fun DeviceRow(device: Device, view: View, arrivals: Flow<Arrival>, actions: HomeActions) {
    var open by rememberSaveable(device.id) { mutableStateOf(false) }
    var asking by rememberSaveable(device.id) { mutableStateOf(false) }
    var fetch by remember(device.id) { mutableStateOf<Fetch?>(null) }
    LaunchedEffect(device.id) {
        arrivals.collect { if (fetch == Fetch.COMING && it.device == device.id && it.way == Way.HERE) fetch = Fetch.HERE }
    }
    LaunchedEffect(fetch) {
        if (fetch != Fetch.COMING) return@LaunchedEffect
        delay(FETCHING_MS)
        fetch = Fetch.FAILED
    }
    // There is another one now.
    LaunchedEffect(device.hasOlderClip) { if (device.hasOlderClip && fetch == Fetch.HERE) fetch = null }
    val now = rememberNow()
    val words = words()

    Column {
        val turned by animateFloatAsState(if (open) 180f else 0f)
        val label = stringResource(if (open) R.string.hide_details else R.string.show_details)
        Row(
            Modifier
                .fillMaxWidth()
                .clickable(onClickLabel = label) { open = !open }
                .padding(16.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            StateMark(device.state)
            Column(Modifier.weight(1f)) {
                // The state goes below the name if the letters are large.
                FlowRow(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
                    Text(
                        device.name,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        style = MaterialTheme.typography.bodyLarge,
                    )
                    Quiet(words.state(device.state), Modifier.align(Alignment.CenterVertically))
                }
                Quiet(words.deviceLine(device, now))
            }
            Icon(
                painterResource(R.drawable.ic_expand),
                contentDescription = null,
                Modifier.graphicsLayer { rotationZ = turned },
                MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        AnimatedVisibility(open) {
            Column(
                Modifier.padding(start = 40.dp, end = 16.dp, bottom = 16.dp),
                Arrangement.spacedBy(4.dp),
            ) {
                words.deviceDetail(device, view.devices, now).forEach { Quiet(it) }
                fetch?.let { Quiet(stringResource(it.says), Modifier.semantics { liveRegion = LiveRegionMode.Polite }) }
                FlowRow(Modifier.padding(top = 8.dp), Arrangement.spacedBy(8.dp)) {
                    // Neither of the two may be paused, or nothing comes.
                    val canCome = device.state == DeviceState.CONNECTED && !view.paused && !device.paused
                    if (device.hasOlderClip && canCome && fetch != Fetch.COMING) {
                        SmallButton(stringResource(R.string.get_last_clip)) {
                            actions.getLastClip(device.id)
                            fetch = Fetch.COMING
                        }
                    }
                    SmallButton(stringResource(R.string.remove)) { asking = true }
                }
            }
        }
    }
    if (asking) {
        RemoveDialog(device, view.devices, onDismiss = { asking = false }) { introduced ->
            asking = false
            actions.remove(device.id, introduced)
        }
    }
}
