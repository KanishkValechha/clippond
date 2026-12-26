package app.clippond

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation3.runtime.NavKey
import androidx.navigation3.runtime.entryProvider
import androidx.navigation3.runtime.rememberNavBackStack
import androidx.navigation3.ui.NavDisplay
import app.clippond.home.HomeActions
import app.clippond.home.HomeScreen
import app.clippond.pairing.EnterCodeScreen
import app.clippond.pairing.LinkScreen
import app.clippond.pairing.PairedScreen
import app.clippond.pairing.PairingProgress
import app.clippond.pairing.ScanScreen
import app.clippond.rust.PairingAttempt
import app.clippond.rust.View
import app.clippond.rust.linkAddresses
import app.clippond.send.SendClipboardActivity
import app.clippond.settings.SettingsScreen
import app.clippond.sync.SyncService
import app.clippond.sync.SyncState
import app.clippond.ui.MessageScreen
import app.clippond.ui.words
import kotlinx.serialization.Serializable

@Serializable private data object Home : NavKey
@Serializable private data object Settings : NavKey
@Serializable private data object Scan : NavKey
@Serializable private data object EnterCode : NavKey
@Serializable private data object Link : NavKey
@Serializable private data class Paired(val device: String) : NavKey

@Composable
fun ClippondUi(app: ClippondApp, opened: OpenedLink) {
    val state by app.engine.state.collectAsStateWithLifecycle()
    when (val s = state) {
        SyncState.Starting -> Unit // It takes a few milliseconds.
        is SyncState.Broken -> MessageScreen(words().broken(s.damagedKey))
        is SyncState.Running -> Screens(app, s.view, opened)
    }
}

@Composable
private fun Screens(app: ClippondApp, view: View, opened: OpenedLink) {
    val stack = rememberNavBackStack(Home)
    val context = LocalContext.current
    val engine = app.engine
    val back: () -> Unit = { if (stack.size > 1) stack.removeAt(stack.lastIndex) }

    LaunchedEffect(opened.isNew) {
        if (opened.isNew) {
            stack.removeAll { it == Link }
            stack.add(Link)
            opened.isNew = false
        }
    }
    val attempt = view.attempt
    LaunchedEffect(attempt) {
        if (attempt is PairingAttempt.Paired) {
            SyncService.start(context)
            stack.removeAll { it != Home }
            stack.add(Paired(attempt.device))
            engine.tell { cancelPairing() }
        }
    }

    // So that a failed attempt comes back to the address that was typed.
    val screens = rememberSaveableStateHolder()
    if (attempt is PairingAttempt.Connecting || attempt is PairingAttempt.Failed) {
        PairingProgress(attempt) { engine.tell { cancelPairing() } }
        return
    }
    screens.SaveableStateProvider("screens") {
        NavDisplay(
            backStack = stack,
            onBack = back,
            entryProvider = entryProvider {
                entry<Home> {
                    val actions = HomeActions(
                        scan = { stack.add(Scan) },
                        enterCode = { stack.add(EnterCode) },
                        settings = { stack.add(Settings) },
                        sendClipboard = { context.startActivity(SendClipboardActivity.intent(context)) },
                        setPaused = { engine.tell { setPaused(it) } },
                        getLastClip = { engine.tell { getLastClip(it) } },
                        remove = { device, introduced -> engine.tell { removeDevice(device, introduced) } },
                        dismiss = { engine.tell { dismissNotice(it) } },
                    )
                    HomeScreen(view, engine.arrivals, actions)
                }
                entry<Settings> {
                    SettingsScreen(view, back) { engine.tell { setName(it) } }
                }
                entry<Scan> {
                    ScanScreen(
                        onLink = { engine.tell { pairWithLink(it) } },
                        onEnterCode = { stack.add(EnterCode) },
                        onBack = back,
                    )
                }
                entry<EnterCode> {
                    EnterCodeScreen(
                        onLink = { engine.tell { pairWithLink(it) } },
                        onCode = { address, code -> engine.tell { pairWithCode(address, code) } },
                        onBack = back,
                    )
                }
                entry<Link> {
                    val link = opened.link
                    // Android ended the app meanwhile, and the link is gone.
                    if (link == null) LaunchedEffect(Unit) { back() }
                    // Another link starts afresh, so that a tap meant for this one can't accept it.
                    else key(link) {
                        val addresses = remember { linkAddresses(link) }
                        // It stays, so that a failed attempt can be tried again.
                        LinkScreen(addresses, onBack = back) { engine.tell { pairWithLink(link) } }
                    }
                }
                entry<Paired> { key ->
                    val resume = { engine.tell { setPaused(false) } }
                    PairedScreen(view, key.device, engine.arrivals, resume, onDone = back)
                }
            },
        )
    }
}
