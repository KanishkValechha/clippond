package app.clippond.keyboard.setup

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.ui.Card
import app.clippond.ui.Quiet
import app.clippond.ui.SmallButton
import app.clippond.ui.about

/** Offers the keyboard or Hinglish on it, or says that another one took its place. `onDismiss` is null where it can't be put away. */
@Composable
fun OfferCard(offer: KeyboardOffer, onAccept: () -> Unit, onDismiss: (() -> Unit)?) {
    val (title, text, accept) = when (offer) {
        KeyboardOffer.NONE -> return
        KeyboardOffer.SET_UP -> Triple(R.string.setup_offer, R.string.setup_offer_text, R.string.setup_start)
        KeyboardOffer.SWITCH_BACK -> Triple(R.string.setup_lost, R.string.setup_lost_text, R.string.setup_switch_back)
        KeyboardOffer.HINGLISH -> Triple(R.string.setup_hinglish, null, R.string.setup_add)
    }
    Card {
        Column(Modifier.padding(16.dp)) {
            Text(stringResource(title))
            if (text != null) Quiet(stringResource(text))
            FlowRow(
                Modifier.fillMaxWidth().padding(top = 12.dp),
                Arrangement.spacedBy(8.dp, Alignment.End),
            ) {
                if (onDismiss != null) {
                    val dismiss = stringResource(R.string.setup_no_thanks)
                    TextButton(onDismiss, Modifier.about(dismiss, title)) { Text(dismiss) }
                }
                val label = stringResource(accept)
                SmallButton(label, Modifier.about(label, title), onAccept)
            }
        }
    }
}
