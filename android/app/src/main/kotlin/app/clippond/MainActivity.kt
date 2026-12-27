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
import app.clippond.sync.SyncService
import app.clippond.sync.SyncState
import app.clippond.ui.ClippondTheme
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/** The last pairing link that another app opened. It is secret, so it is never saved. */
class OpenedLink : ViewModel() {
    var link by mutableStateOf<String?>(null)

    /** The user has yet to see it. */
    var isNew by mutableStateOf(false)
}

class MainActivity : ComponentActivity() {
    private val opened: OpenedLink by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // Or the user may not see what they agree to.
        window.setHideOverlayWindows(true)
        if (savedInstanceState == null) take(intent)
        setContent {
            ClippondTheme { ClippondUi(app, opened) }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        take(intent)
    }

    override fun onStart() {
        super.onStart()
        app.engine.start()
        lifecycleScope.launch {
            val state = app.engine.state.first { it is SyncState.Running }
            if (state.hasDevices) SyncService.start(this@MainActivity)
            app.engine.tell { probe() }
        }
    }

    private fun take(intent: Intent) {
        // From the list of recent apps, it is a link that was opened before.
        val old = intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
        if (intent.action == Intent.ACTION_VIEW && !old) {
            opened.link = intent.dataString
            opened.isNew = true
        }
    }
}
