package app.clippond

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.lifecycleScope
import app.clippond.keyboard.settings.asksForKeyboardSettings
import app.clippond.sync.SyncService
import app.clippond.sync.SyncState
import app.clippond.ui.ClippondTheme
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/** What this was opened for. */
class Opened : ViewModel() {
    /** The last pairing link that another app opened. It is secret, so it is never saved. */
    var link by mutableStateOf<String?>(null)

    /** The user has yet to see it. */
    var isNew by mutableStateOf(false)

    /** The keyboard asked for its settings, and they have yet to be shown. */
    var keyboardSettings by mutableStateOf<Intent?>(null)

    fun take(intent: Intent) {
        // From the list of recent apps, it was opened before.
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        // Of two that come before anything shows, the later one counts.
        if (intent.asksForKeyboardSettings()) {
            keyboardSettings = intent
            isNew = false
        }
        if (intent.action == Intent.ACTION_VIEW) {
            link = intent.dataString
            isNew = true
            keyboardSettings = null
        }
    }
}

class MainActivity : ComponentActivity() {
    private val opened: Opened by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // Or the user may not see what they agree to.
        window.setHideOverlayWindows(true)
        // After a turn of the phone or a new start of the app, that is what it was opened for long ago.
        if (savedInstanceState == null) opened.take(intent)
        setContent {
            ClippondTheme { ClippondUi(app, opened) }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        opened.take(intent)
    }

    override fun onStart() {
        super.onStart()
        app.engine.start()
        app.updater.seen(true)
        lifecycleScope.launch {
            val state = app.engine.state.first { it is SyncState.Running }
            if (state.hasDevices) SyncService.start(this@MainActivity)
            app.engine.tell { probe() }
        }
    }

    override fun onResume() {
        super.onResume()
        app.updater.inFront(true)
    }

    override fun onPause() {
        app.updater.inFront(false)
        super.onPause()
    }

    override fun onStop() {
        // Somebody who turns the phone is still looking.
        if (!isChangingConfigurations) app.updater.seen(false)
        super.onStop()
    }
}
