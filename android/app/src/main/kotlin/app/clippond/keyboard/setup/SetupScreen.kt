package app.clippond.keyboard.setup

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.keyboard.settings.TryIt
import app.clippond.keyboard.settings.WhatStays
import app.clippond.ui.Card
import app.clippond.ui.Heading
import app.clippond.ui.LocalStateColors
import app.clippond.ui.MainButton
import app.clippond.ui.Page
import app.clippond.ui.Quiet

/** The two things that only the user can do, in Android's own windows. */
@Composable
fun SetupScreen(
    status: KeyboardStatus,
    /** Whether the user lets the keyboard send copies. */
    sends: Boolean,
    onOpenList: () -> Unit,
    onChoose: () -> Unit,
    onBack: () -> Unit,
) {
    Page(stringResource(R.string.setup_title), onBack) {
        if (status.chosen) {
            val text = if (sends) R.string.setup_works_text else R.string.setup_works_not_sending
            Step(R.string.setup_works, stringResource(text), done = true)
            TryIt(inUse = true)
            MainButton(stringResource(R.string.done), onClick = onBack)
        } else {
            Text(stringResource(R.string.setup_why), style = MaterialTheme.typography.bodyLarge)
            if (!status.enabled) {
                Heading(stringResource(R.string.setup_warning))
                Quiet(stringResource(R.string.setup_warning_text))
                Card { WhatStays() }
                Quiet(stringResource(R.string.setup_switch))
            }
            Step(R.string.setup_turn_on, stringResource(R.string.setup_turn_on_text), status.enabled)
            if (!status.enabled) MainButton(stringResource(R.string.setup_open_list), onClick = onOpenList)
            Step(R.string.setup_choose, stringResource(R.string.setup_choose_text), done = false)
            MainButton(stringResource(R.string.setup_choose_button), status.enabled, onChoose)
        }
        Heading(stringResource(R.string.setup_good_to_know))
        listOf(R.string.setup_spare, R.string.setup_secure, R.string.setup_updates)
            .forEach { Quiet(stringResource(it)) }
    }
}

@Composable
private fun Step(title: Int, text: String, done: Boolean) {
    val state = if (done) stringResource(R.string.done) else null
    Card {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(16.dp)
                .semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
            Arrangement.spacedBy(12.dp),
        ) {
            Icon(
                painterResource(if (done) R.drawable.ic_done else R.drawable.ic_waiting),
                state,
                tint = if (done) LocalStateColors.current.good else MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Column {
                Text(stringResource(title))
                Quiet(text)
            }
        }
    }
}
