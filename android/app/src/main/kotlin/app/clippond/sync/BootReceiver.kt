package app.clippond.sync

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import app.clippond.app
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** Goes on after the phone restarts and after an update of the app. */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_BOOT_COMPLETED && intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) {
            return
        }
        val app = context.app
        val pending = goAsync()
        app.scope.launch {
            try {
                // After an update, Android lets us start the service for 20 seconds, and later it throws.
                val state = withTimeoutOrNull(15_000) { app.engine.state.first { it != SyncState.Starting } }
                if (state?.hasDevices == true) SyncService.start(app)
            } finally {
                pending.finish()
            }
        }
    }
}
