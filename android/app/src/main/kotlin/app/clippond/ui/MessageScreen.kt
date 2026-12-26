package app.clippond.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import app.clippond.R

@Composable
fun MessageScreen(message: String) {
    Page(stringResource(R.string.app_name)) {
        Text(message, style = MaterialTheme.typography.bodyLarge)
    }
}
