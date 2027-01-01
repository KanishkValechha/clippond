package app.clippond

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation3.runtime.NavKey
import androidx.navigation3.runtime.entryProvider
import androidx.navigation3.runtime.rememberNavBackStack
import app.clippond.home.HomeActions
import app.clippond.home.HomeScreen
import app.clippond.keyboard.settings.KeyboardPage
import app.clippond.keyboard.settings.KeyboardPageScreen
import app.clippond.keyboard.settings.KeyboardSettingsScreen
import app.clippond.keyboard.settings.keyboardPage
import app.clippond.keyboard.settings.keyboardPageActions
import app.clippond.keyboard.setup.KeyboardOffer
import app.clippond.keyboard.setup.SetupScreen
import app.clippond.pairing.EnterCodeScreen
import app.clippond.pairing.LinkScreen
import app.clippond.pairing.PairedScreen
import app.clippond.pairing.PairingProgress
import app.clippond.pairing.ScanScreen
import app.clippond.rust.PairingAttempt
import app.clippond.rust.View
import app.clippond.rust.linkAddresses
import app.clippond.send.SendClipboardActivity
import app.clippond.settings.LicenceScreen
import app.clippond.settings.LicencesScreen
import app.clippond.settings.SettingsScreen
import app.clippond.sync.SyncService
import app.clippond.sync.SyncState
import app.clippond.ui.Changing
import app.clippond.ui.MessageScreen
import app.clippond.ui.Pages
import app.clippond.ui.words
import app.clippond.update.UpdateCard
import app.clippond.update.UpdateSettings
import app.clippond.update.card
import app.clippond.update.rememberUpdateActions
import kotlinx.serialization.Serializable

@Serializable private data object Home : NavKey
@Serializable private data object Settings : NavKey
@Serializable private data object Scan : NavKey
@Serializable private data object EnterCode : NavKey
@Serializable private data object Link : NavKey
@Serializable private data object Pairing : NavKey
@Serializable private data class Paired(val device: String) : NavKey
@Serializable private data object KeyboardSetup : NavKey
@Serializable private data object KeyboardSettings : NavKey
@Serializable private data class KeyboardSettingsPage(val page: KeyboardPage) : NavKey
@Serializable private data object Licences : NavKey
@Serializable private data class Licence(val path: String) : NavKey

@Composable
fun ClippondUi(app: ClippondApp, opened: Opened) {
    val state by app.engine.state.collectAsStateWithLifecycle()
    when (val s = state) {
        SyncState.Starting -> Unit // It takes a few milliseconds.
        is SyncState.Broken -> MessageScreen(words().broken(s.damagedKey))
        is SyncState.Running -> Screens(app, s.view, opened)
    }
}

private val PairingAttempt?.isOpen get() = this is PairingAttempt.Connecting || this is PairingAttempt.Failed

@Composable
private fun Screens(app: ClippondApp, view: View, opened: Opened) {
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
    // An attempt lies on top of all pages until it is over or the user leaves. `attempt` stays while it slides out.
    var attempt by remember { mutableStateOf(view.attempt) }
    var pairing by remember { mutableStateOf(view.attempt.isOpen) }
    LaunchedEffect(view.attempt) {
        val now = view.attempt
        pairing = now.isOpen
        if (now.isOpen) attempt = now
        if (now is PairingAttempt.Paired) {
            SyncService.start(context)
            stack.removeAll { it != Home }
            stack.add(Paired(now.device))
            engine.tell { cancelPairing() }
        }
    }
    val leavePairing = {
        pairing = false
        engine.tell { cancelPairing() }
    }

    val keyboard = app.keyboardSetup
    val status by keyboard.status.collectAsStateWithLifecycle()
    val offer by keyboard.offer.collectAsStateWithLifecycle()
    val settings by app.keyboardSettings.now.collectAsStateWithLifecycle()
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { keyboard.look() }
    val updates by app.updater.view.collectAsStateWithLifecycle()
    val updateActions = rememberUpdateActions(app.updater)
    // Tapping it again can't put the same page on top of itself.
    val open = { key: NavKey -> if (stack.last() != key) stack.add(key) }
    val pages = remember(app) {
        keyboardPageActions(app, open = { open(KeyboardSettingsPage(it)) }, setUp = { open(KeyboardSetup) })
    }
    LaunchedEffect(opened.keyboardSettings) {
        val asked = opened.keyboardSettings ?: return@LaunchedEffect
        stack.removeAll { it != Home }
        stack.add(KeyboardSettings)
        asked.keyboardPage()?.let { stack.add(KeyboardSettingsPage(it)) }
        opened.keyboardSettings = null
    }

    Pages(if (pairing) stack + Pairing else stack, { if (pairing) leavePairing() else back() }, entryProvider {
        entry<Home> {
            val actions = HomeActions(
                scan = { open(Scan) },
                enterCode = { open(EnterCode) },
                settings = { open(Settings) },
                sendClipboard = { context.startActivity(SendClipboardActivity.intent(context)) },
                setPaused = { engine.tell { setPaused(it) } },
                getLastClip = { engine.tell { getLastClip(it) } },
                remove = { device, introduced -> engine.tell { removeDevice(device, introduced) } },
                dismiss = { engine.tell { dismissNotice(it) } },
                // One that is still turned on only has to be chosen again.
                acceptKeyboard = { card ->
                    when {
                        card == KeyboardOffer.HINGLISH -> keyboard.addHinglish()
                        card == KeyboardOffer.SWITCH_BACK && status.enabled -> keyboard.choose()
                        else -> open(KeyboardSetup)
                    }
                },
                dismissKeyboard = { card ->
                    if (card == KeyboardOffer.HINGLISH) keyboard.answerHinglish() else keyboard.dismiss()
                },
            )
            HomeScreen(view, offer, engine.arrivals, actions) {
                Changing(updates, { it?.card }) { now -> now?.let { UpdateCard(it, updateActions) } }
            }
        }
        entry<Settings> {
            SettingsScreen(
                view,
                status.chosen,
                onKeyboard = { open(KeyboardSettings) },
                onLicences = { open(Licences) },
                onBack = back,
                onName = { engine.tell { setName(it) } },
            ) {
                updates?.let { UpdateSettings(it, updateActions) }
            }
        }
        entry<KeyboardSetup> {
            SetupScreen(status, settings.sendCopies, { keyboard.openList(context) }, keyboard::choose, back)
        }
        entry<KeyboardSettings> { KeyboardSettingsScreen(settings, status.chosen, pages, back) }
        entry<KeyboardSettingsPage> { key ->
            KeyboardPageScreen(key.page, settings, status.chosen, pages, back)
        }
        entry<Licences> { LicencesScreen({ open(Licence(it)) }, back) }
        entry<Licence> { key -> LicenceScreen(key.path, back) }
        entry<Scan> {
            ScanScreen(
                onLink = { engine.tell { pairWithLink(it) } },
                onEnterCode = { open(EnterCode) },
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
            PairedScreen(
                view,
                key.device,
                engine.arrivals,
                if (status.chosen) KeyboardOffer.NONE else KeyboardOffer.SET_UP,
                onKeyboard = { open(KeyboardSetup) },
                onResume = resume,
                onDone = back,
            )
        }
        // What was open before is still below, and a failed attempt goes back to it.
        entry<Pairing> { attempt?.let { PairingProgress(it, leavePairing) } }
    })
}
