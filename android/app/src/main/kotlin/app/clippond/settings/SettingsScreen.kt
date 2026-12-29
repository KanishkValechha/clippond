package app.clippond.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import app.clippond.BuildConfig
import app.clippond.R
import app.clippond.keyboard.settings.PageRow
import app.clippond.rust.View
import app.clippond.setup.AddTile
import app.clippond.setup.Permissions
import app.clippond.ui.Card
import app.clippond.ui.Page
import app.clippond.ui.Quiet

@Composable
fun SettingsScreen(
    view: View,
    keyboardInUse: Boolean,
    onKeyboard: () -> Unit,
    onLicences: () -> Unit,
    onBack: () -> Unit,
    onName: (String) -> Unit,
    updates: @Composable () -> Unit = {},
) {
    Page(stringResource(R.string.settings), onBack) {
        NameField(view.name, onName)
        Card {
            val inUse = if (keyboardInUse) R.string.set_keyboard_in_use else R.string.set_not_in_use
            PageRow(stringResource(R.string.set_keyboard), stringResource(inUse), onClick = onKeyboard)
        }
        AddTile()
        Permissions()
        updates()
        Card {
            Fact(stringResource(R.string.port), view.port?.toString() ?: stringResource(R.string.port_none))
            HorizontalDivider()
            Fact(stringResource(R.string.version), BuildConfig.VERSION_NAME)
            HorizontalDivider()
            PageRow(stringResource(R.string.licences), null, onClick = onLicences)
        }
    }
}

@Composable
private fun NameField(name: String, onName: (String) -> Unit) {
    var typed by rememberSaveable(name) { mutableStateOf(name) }
    val focus = LocalFocusManager.current
    val changed = typed.isNotBlank() && typed.trim() != name
    val save = {
        if (changed) onName(typed.trim())
        focus.clearFocus()
    }
    OutlinedTextField(
        typed,
        { typed = it },
        Modifier.fillMaxWidth(),
        label = { Text(stringResource(R.string.name_of_phone)) },
        trailingIcon = { if (changed) TextButton(save) { Text(stringResource(R.string.save)) } },
        singleLine = true,
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions { save() },
    )
}

@Composable
private fun Fact(name: String, value: String) {
    Row(
        Modifier
            .fillMaxWidth()
            .semantics(mergeDescendants = true) {}
            .padding(16.dp),
        Arrangement.SpaceBetween,
    ) {
        Text(name)
        Quiet(value)
    }
}
