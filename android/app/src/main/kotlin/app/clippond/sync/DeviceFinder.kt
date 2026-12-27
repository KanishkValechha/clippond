package app.clippond.sync

import android.content.Context
import android.content.Intent
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.os.PowerManager
import app.clippond.rust.DeviceState
import java.net.Inet4Address
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Looks on the local network for devices that moved to another address. It does so
 * for a short while when that can have happened, as listening costs battery.
 */
class DeviceFinder(private val context: Context, private val engine: SyncEngine) {
    private val nsd = context.getSystemService(NsdManager::class.java)
    private val power = context.getSystemService(PowerManager::class.java)
    private val wifi = context.getSystemService(WifiManager::class.java)

    @OptIn(FlowPreview::class)
    suspend fun run() {
        val screen = context.broadcasts(Intent.ACTION_SCREEN_ON, Intent.ACTION_SCREEN_OFF).map { }
        val lost = engine.state.map(::isOneMissing).distinctUntilChanged().filter { it }.map { }
        merge(screen, lost, context.networkChanges()).debounce(500).collectLatest {
            if (power.isInteractive && isOneMissing(engine.state.value)) search()
        }
    }

    private fun isOneMissing(state: SyncState) =
        state is SyncState.Running && state.view.devices.any { it.state != DeviceState.CONNECTED }

    private suspend fun search() {
        // Otherwise Wi-Fi may drop the answers.
        val lock = wifi.createMulticastLock("Clippond:finder")
        lock.acquire()
        try {
            withTimeoutOrNull(SEARCH_MS) {
                nsd.look("_clippond._tcp").collect(::tell)
            }
        } finally {
            lock.release()
        }
    }

    private suspend fun tell(found: NsdServiceInfo) {
        val service = nsd.resolve(found) ?: return
        val at = service.addresses().filterIsInstance<Inet4Address>().map { "${it.hostAddress}:${service.port}" }
        engine.running().discovered(service.serviceName, at)
    }

    private companion object {
        const val SEARCH_MS = 30_000L
    }
}
