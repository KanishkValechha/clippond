package app.clippond.update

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
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.clippond.BuildConfig
import app.clippond.R
import app.clippond.rust.UpdateOffer
import app.clippond.rust.pageOf
import app.clippond.ui.Card
import app.clippond.ui.SmallButton
import app.clippond.ui.words

/** The same for as long as the card is about the same thing, whatever the percent. */
val UpdateView.card: Any?
    get() = when (doing) {
        is Doing.Fetching, Doing.Waiting, Doing.Installing, is Doing.Failed -> doing::class
        else -> state.offer?.version ?: wasUpdated
    }

/** The one thing about new versions that matters right now, if any. */
@Composable
fun UpdateCard(view: UpdateView, actions: UpdateActions) {
    val offer = view.state.offer
    when (val doing = view.doing) {
        // TalkBack says that it begins, and not every percent.
        is Doing.Fetching -> Message(stringResource(R.string.update_fetching, doing.percent), isNews = doing.percent == 0)
        Doing.Waiting -> Message(stringResource(R.string.update_waiting))
        Doing.Installing -> Message(stringResource(R.string.update_installing))
        is Doing.Failed -> Failed(doing.why, offer, actions)
        else -> when {
            offer != null -> Offered(offer, view, actions)
            view.wasUpdated -> Updated(actions)
        }
    }
}

@Composable
private fun Offered(offer: UpdateOffer, view: UpdateView, actions: UpdateActions) {
    val parts = listOf(
        stringResource(R.string.update_out, offer.version),
        offer.notes,
        if (view.mayInstall) "" else stringResource(R.string.update_needs_permission),
        if (view.mayInstall || !view.state.byItself) "" else stringResource(R.string.update_then_by_itself),
    )
    Message(parts.filter { it.isNotEmpty() }.joinToString(" ")) {
        Other(R.string.update_skip, actions.skip)
        Other(R.string.update_whats_new) { actions.open(offer.page) }
        First(R.string.update_now, actions.install)
    }
}

@Composable
private fun Updated(actions: UpdateActions) {
    Message(stringResource(R.string.update_was_updated, BuildConfig.VERSION_NAME)) {
        Other(R.string.update_whats_new) {
            actions.dismissNews()
            pageOf(BuildConfig.VERSION_NAME)?.let(actions.open)
        }
        Other(R.string.dismiss, actions.dismissNews)
    }
}

@Composable
private fun Failed(why: Trouble, offer: UpdateOffer?, actions: UpdateActions) = Message(words().trouble(why)) {
    // Nobody should fetch by hand what we have just refused.
    if (offer != null && why != Trouble.NOT_OURS) {
        Other(R.string.update_download) { actions.open(offer.page) }
    }
    if (why != Trouble.BROKEN) First(R.string.try_again, actions.install)
}

@Composable
private fun Message(text: String, isNews: Boolean = true, buttons: (@Composable () -> Unit)? = null) {
    Card {
        Column(Modifier.padding(16.dp)) {
            Text(text, Modifier.semantics { if (isNews) liveRegion = LiveRegionMode.Polite })
            if (buttons == null) return@Column
            FlowRow(
                Modifier.fillMaxWidth().padding(top = 12.dp),
                Arrangement.spacedBy(8.dp, Alignment.End),
            ) {
                buttons()
            }
        }
    }
}

@Composable
private fun First(label: Int, onClick: () -> Unit) = SmallButton(stringResource(label), onClick = onClick)

@Composable
private fun Other(label: Int, onClick: () -> Unit) = TextButton(onClick) { Text(stringResource(label)) }
