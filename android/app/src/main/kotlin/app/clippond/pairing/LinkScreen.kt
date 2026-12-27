package app.clippond.pairing

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.rust.LinkAddress
import app.clippond.rust.Reach
import app.clippond.ui.Card
import app.clippond.ui.Heading
import app.clippond.ui.MainButton
import app.clippond.ui.Page
import app.clippond.ui.SecondButton
import kotlinx.coroutines.delay

/** Any web page can open a pairing link, so one from outside only asks. Without `addresses` it is no good. */
@Composable
fun LinkScreen(addresses: List<LinkAddress>, onBack: () -> Unit, onPair: () -> Unit) {
    // A tap meant for whatever was here before must not count.
    var ready by remember { mutableStateOf(false) }
    val inFront = LocalWindowInfo.current.isWindowFocused
    LaunchedEffect(addresses, inFront) {
        ready = false
        if (inFront) {
            delay(1000)
            ready = true
        }
    }
    Page(stringResource(R.string.link_title), onBack) {
        if (addresses.isEmpty()) {
            Text(stringResource(R.string.error_bad_link), style = MaterialTheme.typography.bodyLarge)
            return@Page
        }
        Text(stringResource(R.string.link_text), style = MaterialTheme.typography.bodyLarge)
        Heading(stringResource(R.string.link_leads_to))
        Card {
            addresses.forEach { Address(it) }
        }
        MainButton(stringResource(R.string.pair), ready, onPair)
        SecondButton(stringResource(R.string.cancel), onClick = onBack)
    }
}

@Composable
private fun Address(leads: LinkAddress) {
    val mark = when (leads.reach) {
        Reach.INTERNET -> stringResource(R.string.link_internet)
        Reach.VPN -> stringResource(R.string.path_vpn)
        Reach.LOCAL -> null
    }
    Text(
        listOfNotNull(leads.address, mark).joinToString(", "),
        Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
        color = if (leads.reach == Reach.INTERNET) MaterialTheme.colorScheme.error else Color.Unspecified,
    )
}
