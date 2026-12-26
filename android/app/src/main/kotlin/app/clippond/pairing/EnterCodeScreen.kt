package app.clippond.pairing

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import app.clippond.R
import app.clippond.ui.MainButton
import app.clippond.ui.Page
import app.clippond.ui.SecondButton

/** For when the camera is no help. */
@Composable
fun EnterCodeScreen(onLink: (String) -> Unit, onCode: (String, String) -> Unit, onBack: () -> Unit) {
    var address by rememberSaveable { mutableStateOf("") }
    // These two are secret, so they are not saved with the screen.
    var code by remember { mutableStateOf("") }
    var link by remember { mutableStateOf("") }
    val digits = code.filter(Char::isDigit)
    val ready = address.isNotBlank() && digits.length == 6
    val pair = { if (ready) onCode(address.trim(), digits) }

    Page(stringResource(R.string.enter_title), onBack) {
        Text(stringResource(R.string.enter_help), style = MaterialTheme.typography.bodyLarge)
        Field(
            address,
            { if (isPairingLink(it.trim())) link = it.trim() else address = it },
            R.string.address,
            KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri, imeAction = ImeAction.Next),
            placeholder = stringResource(R.string.address_hint),
        )
        Field(
            code,
            { code = it },
            R.string.code,
            KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Go),
            KeyboardActions { pair() },
        )
        MainButton(stringResource(R.string.pair), ready) { pair() }
        HorizontalDivider()
        Text(stringResource(R.string.or_link), style = MaterialTheme.typography.bodyLarge)
        val pairByLink = { if (link.isNotBlank()) onLink(link.trim()) }
        Field(
            link,
            { link = it },
            R.string.link,
            KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
            KeyboardActions { pairByLink() },
        )
        if (link.isNotBlank()) SecondButton(stringResource(R.string.pair)) { pairByLink() }
    }
}

@Composable
private fun Field(
    value: String,
    onChange: (String) -> Unit,
    label: Int,
    keyboard: KeyboardOptions,
    actions: KeyboardActions = KeyboardActions.Default,
    placeholder: String? = null,
) {
    OutlinedTextField(
        value,
        onChange,
        Modifier.fillMaxWidth(),
        label = { Text(stringResource(label)) },
        placeholder = placeholder?.let { { Text(it) } },
        singleLine = true,
        keyboardOptions = keyboard,
        keyboardActions = actions,
    )
}
