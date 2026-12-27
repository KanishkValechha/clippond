package app.clippond.keyboard.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.ui.Card
import app.clippond.ui.MainButton
import app.clippond.ui.Quiet

/** Adding one, and all there are. A shortcut that exists gets the new text. */
@Composable
fun Shortcuts(now: KeyboardSettings, act: PageActions) {
    var short by rememberSaveable { mutableStateOf("") }
    var long by rememberSaveable { mutableStateOf("") }
    Quiet(stringResource(R.string.set_shortcuts_text))
    OutlinedTextField(
        short,
        // It is typed as one word, in whatever case.
        { typed -> short = typed.filterNot(Char::isWhitespace).lowercase() },
        Modifier.fillMaxWidth(),
        label = { Text(stringResource(R.string.set_shortcut_short)) },
        singleLine = true,
        keyboardOptions = KeyboardOptions(
            capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, imeAction = ImeAction.Next,
        ),
    )
    OutlinedTextField(
        long,
        { long = it },
        Modifier.fillMaxWidth(),
        label = { Text(stringResource(R.string.set_shortcut_long)) },
        maxLines = 4,
    )
    MainButton(stringResource(R.string.set_shortcut_add), enabled = short.isNotEmpty() && long.isNotBlank()) {
        val new = short to long
        act.change { copy(shortcuts = shortcuts + new) }
        short = ""
        long = ""
    }
    if (now.shortcuts.isEmpty()) return
    Card {
        now.shortcuts.toSortedMap().entries.forEachIndexed { i, (short, long) ->
            if (i > 0) HorizontalDivider()
            RemovableRow(short, long) { act.change { copy(shortcuts = shortcuts - short) } }
        }
    }
}

@Composable
fun RemovableRow(title: String, note: String?, onRemove: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(start = 16.dp, top = 4.dp, end = 4.dp, bottom = 4.dp),
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title)
            note?.let { Quiet(it) }
        }
        IconButton(onRemove) {
            Icon(painterResource(R.drawable.ic_tool_close), stringResource(R.string.set_remove_one, title))
        }
    }
}
