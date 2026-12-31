package app.clippond.pairing

import android.Manifest.permission.CAMERA
import android.content.pm.PackageManager.PERMISSION_GRANTED
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.withResumed
import app.clippond.R
import app.clippond.setup.appSettings
import app.clippond.setup.askPermission
import app.clippond.ui.MainButton
import app.clippond.ui.Page
import app.clippond.ui.SecondButton

@Composable
fun ScanScreen(onLink: (String) -> Unit, onEnterCode: () -> Unit, onBack: () -> Unit) {
    val context = LocalContext.current
    val isAllowed = { ContextCompat.checkSelfPermission(context, CAMERA) == PERMISSION_GRANTED }
    var allowed by remember { mutableStateOf(isAllowed()) }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { allowed = isAllowed() }

    Page(stringResource(R.string.pair_title), onBack) {
        if (allowed) {
            Text(stringResource(R.string.scan_help), style = MaterialTheme.typography.bodyLarge)
            // Held sideways, a square as wide as the page would not fit.
            val height = with(LocalDensity.current) { LocalWindowInfo.current.containerSize.height.toDp() }
            Scanner(
                Modifier
                    .align(Alignment.CenterHorizontally)
                    .widthIn(max = height * 0.6f)
                    .fillMaxWidth()
                    .aspectRatio(1f)
                    .clip(RoundedCornerShape(24.dp)),
                onCode = onLink,
            )
        } else {
            AskForCamera { allowed = isAllowed() }
        }
        SecondButton(stringResource(R.string.enter_code), onClick = onEnterCode)
    }
}

@Composable
private fun AskForCamera(onAnswer: () -> Unit) {
    val ask = askPermission(CAMERA, appSettings(LocalContext.current), onAnswer)
    // Once by itself, when the page has slid in. A refusal for good must not open the settings unasked.
    val first = rememberLauncherForActivityResult(RequestPermission()) { onAnswer() }
    val page = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(page) { page.withResumed { first.launch(CAMERA) } }
    Text(stringResource(R.string.scan_needs_camera), style = MaterialTheme.typography.bodyLarge)
    MainButton(stringResource(R.string.allow_camera), onClick = ask)
}
