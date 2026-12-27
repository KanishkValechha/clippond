package app.clippond.sync

import android.content.Context
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.conflate

/** Calls for each network or VPN that comes, goes or changes, often several for one change. */
fun Context.networkChanges(): Flow<Unit> = callbackFlow {
    val connectivity = getSystemService(ConnectivityManager::class.java)
    val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            trySend(Unit)
        }
        override fun onLost(network: Network) {
            trySend(Unit)
        }
        override fun onLinkPropertiesChanged(network: Network, properties: LinkProperties) {
            trySend(Unit)
        }
    }
    val any = NetworkRequest.Builder().removeCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN).build()
    connectivity.registerNetworkCallback(any, callback)
    awaitClose { connectivity.unregisterNetworkCallback(callback) }
}

/** Has the engine reconnect at once when a network or VPN comes, goes or changes. */
class NetworkWatcher(private val context: Context, private val engine: SyncEngine) {
    suspend fun run() {
        context.networkChanges().conflate().collect {
            engine.running().networkChanged()
            // One change arrives as several calls.
            delay(300)
        }
    }
}
