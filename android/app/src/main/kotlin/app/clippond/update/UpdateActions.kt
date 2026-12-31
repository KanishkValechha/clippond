package app.clippond.update

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler

class UpdateActions(
    val allow: (Boolean) -> Unit,
    val setByItself: (Boolean) -> Unit,
    val allowInstalls: () -> Unit,
    val look: () -> Unit,
    val install: () -> Unit,
    val skip: () -> Unit,
    val dismissNews: () -> Unit,
    val open: (page: String) -> Unit,
)

/** Asks for the permission to install apps where something needs it, and goes on once the user has allowed it. */
@Composable
fun rememberUpdateActions(updater: Updater): UpdateActions {
    val context = LocalContext.current
    val browser = LocalUriHandler.current
    var installs by rememberSaveable { mutableStateOf(false) }
    val answer = rememberLauncherForActivityResult(StartActivityForResult()) {
        if (installs && updater.mayInstall()) updater.installNow()
        installs = false
    }
    val ask = { answer.launch(Installer.question(context)) }
    return UpdateActions(
        allow = updater::allow,
        setByItself = {
            updater.setByItself(it)
            if (it && !updater.mayInstall()) ask()
        },
        allowInstalls = ask,
        look = updater::lookNow,
        install = {
            if (updater.mayInstall()) {
                updater.installNow()
            } else {
                installs = true
                ask()
            }
        },
        skip = updater::skip,
        dismissNews = updater::dismissNews,
        open = {
            try {
                browser.openUri(it)
            } catch (_: IllegalArgumentException) {
                // There is no browser on this phone.
            }
        },
    )
}
