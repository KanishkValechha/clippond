package app.clippond.home

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.rust.Notice
import app.clippond.ui.Card
import app.clippond.ui.words

/** They stay until the user dismisses them. */
@Composable
fun Notices(notices: List<Notice>, onDismiss: (ULong) -> Unit) {
    val words = words()
    notices.forEach { notice ->
        Card {
            Column(Modifier.padding(start = 16.dp, top = 16.dp, end = 8.dp)) {
                val text = words.notice(notice)
                Text(text, Modifier.padding(end = 8.dp).semantics { liveRegion = LiveRegionMode.Polite })
                val dismiss = stringResource(R.string.dismiss)
                TextButton(
                    { onDismiss(notice.id) },
                    Modifier.align(Alignment.End).semantics { contentDescription = "$dismiss: $text" },
                ) {
                    Text(dismiss)
                }
            }
        }
    }
}
