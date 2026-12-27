package app.clippond.pairing

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.rust.PairingAttempt
import app.clippond.ui.MainButton
import app.clippond.ui.Page
import app.clippond.ui.SecondButton
import app.clippond.ui.words

/** An attempt under way, or why it failed. What was open before is still behind it. */
@Composable
fun PairingProgress(attempt: PairingAttempt, onLeave: () -> Unit) {
    BackHandler(onBack = onLeave)
    Page(stringResource(R.string.pairing), onLeave) {
        val aloud = Modifier.semantics { liveRegion = LiveRegionMode.Polite }
        if (attempt is PairingAttempt.Failed) {
            Text(words().pairingError(attempt.why), aloud, style = MaterialTheme.typography.bodyLarge)
            MainButton(stringResource(R.string.try_again), onClick = onLeave)
        } else {
            Row(aloud, Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 3.dp)
                Text(stringResource(R.string.pairing_text), style = MaterialTheme.typography.bodyLarge)
            }
            SecondButton(stringResource(R.string.cancel), onClick = onLeave)
        }
    }
}
