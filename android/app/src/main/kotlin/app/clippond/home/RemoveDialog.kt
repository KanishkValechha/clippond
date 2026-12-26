package app.clippond.home

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.rust.Device
import app.clippond.ui.Quiet
import app.clippond.ui.Words

@Composable
fun RemoveDialog(device: Device, all: List<Device>, onDismiss: () -> Unit, onRemove: (Boolean) -> Unit) {
    var introduced by rememberSaveable { mutableStateOf(false) }
    val names = all.filter { it.id in device.introduced }.joinToString { Words.quoted(it.name) }
    AlertDialog(
        onDismiss,
        title = { Text(stringResource(R.string.remove_title, Words.quoted(device.name))) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(stringResource(R.string.remove_text))
                if (names.isNotEmpty()) {
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .heightIn(min = 48.dp)
                            .toggleable(introduced, role = Role.Checkbox) { introduced = it },
                        Arrangement.spacedBy(12.dp),
                        Alignment.CenterVertically,
                    ) {
                        Checkbox(introduced, onCheckedChange = null)
                        Text(stringResource(R.string.remove_with_introduced, names))
                    }
                    if (!introduced) Quiet(stringResource(R.string.remove_introduced_stay))
                }
            }
        },
        confirmButton = {
            TextButton({ onRemove(introduced) }) { Text(stringResource(R.string.remove)) }
        },
        dismissButton = {
            TextButton(onDismiss) { Text(stringResource(R.string.cancel)) }
        },
    )
}
