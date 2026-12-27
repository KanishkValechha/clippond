package app.clippond.keyboard.settings

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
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

/** Asks before it does something that can't be undone. */
@Composable
fun EraseRow(name: Int, question: Int, text: Int, onErase: () -> Unit) {
    var asks by rememberSaveable { mutableStateOf(false) }
    Box(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button) { asks = true }
            .heightIn(min = 56.dp)
            .padding(16.dp),
        Alignment.CenterStart,
    ) {
        Text(stringResource(name), color = MaterialTheme.colorScheme.error)
    }
    if (asks) Question(question, text, R.string.set_erase, onNo = { asks = false }) {
        asks = false
        onErase()
    }
}

@Composable
fun Question(title: Int, text: Int, yes: Int, onNo: () -> Unit, onYes: () -> Unit) {
    AlertDialog(
        onNo,
        title = { Text(stringResource(title)) },
        text = { Text(stringResource(text)) },
        confirmButton = { TextButton(onYes) { Text(stringResource(yes)) } },
        dismissButton = { TextButton(onNo) { Text(stringResource(R.string.cancel)) } },
    )
}
