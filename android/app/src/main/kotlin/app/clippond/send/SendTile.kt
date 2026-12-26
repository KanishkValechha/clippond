package app.clippond.send

import android.app.PendingIntent.FLAG_UPDATE_CURRENT
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import androidx.core.service.quicksettings.PendingIntentActivityWrapper
import androidx.core.service.quicksettings.TileServiceCompat
import app.clippond.R
import app.clippond.app
import app.clippond.sync.SyncState
import app.clippond.ui.Words
import app.clippond.ui.connected
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** "Send clipboard" in Quick Settings. */
class SendTile : TileService() {
    private var watching: Job? = null

    override fun onStartListening() {
        watching = CoroutineScope(Dispatchers.Main).launch { app.engine.state.collect(::show) }
    }

    override fun onStopListening() {
        watching?.cancel()
    }

    private fun show(state: SyncState) {
        val tile = qsTile ?: return
        val view = (state as? SyncState.Running)?.view
        tile.label = getString(R.string.send_clipboard)
        tile.subtitle = view?.let(Words(resources)::tile)
        val connected = view != null && !view.paused && view.connected().any { !it.paused }
        tile.state = if (connected) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
        tile.updateTile()
    }

    /** A tile has no window, so it can't read the clipboard itself. */
    override fun onClick() {
        val send = SendClipboardActivity.intent(this)
        val opening = PendingIntentActivityWrapper(this, 0, send, FLAG_UPDATE_CURRENT, false)
        TileServiceCompat.startActivityAndCollapse(this, opening)
    }
}
