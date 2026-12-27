package app.clippond.sync

import android.net.Network
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.util.Log
import java.io.IOException
import java.net.InetAddress
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.retryWhen
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull

/** Looks for services of this type on the local network until cancelled. */
fun NsdManager.look(type: String): Flow<NsdServiceInfo> = lookOnce(type).retryWhen { cause, _ ->
    delay(2000)
    cause is IOException
}

private fun NsdManager.lookOnce(type: String): Flow<NsdServiceInfo> = callbackFlow {
    var failed = false
    val listener = object : NsdManager.DiscoveryListener {
        override fun onServiceFound(service: NsdServiceInfo) {
            Log.i("Clippond", "found a ${service.serviceType}")
            trySend(service)
        }
        override fun onStartDiscoveryFailed(type: String, error: Int) {
            failed = true
            close(IOException("discovery failed: $error"))
        }
        override fun onServiceLost(service: NsdServiceInfo) = Unit
        override fun onDiscoveryStarted(type: String) = Unit
        override fun onDiscoveryStopped(type: String) = Unit
        override fun onStopDiscoveryFailed(type: String, error: Int) = Unit
    }
    // On a thread of its own, or `failed` could be set too late.
    discoverServices(type, NsdManager.PROTOCOL_DNS_SD, null as Network?, Runnable::run, listener)
    awaitClose { if (!failed) stopServiceDiscovery(listener) }
}

/** Android 13 answers only one question at a time. */
private val oneAtATime = Mutex()

/** Its addresses and port, or null if it doesn't answer. The first question often gets lost. */
suspend fun NsdManager.resolve(service: NsdServiceInfo): NsdServiceInfo? {
    repeat(4) {
        val answer = if (Build.VERSION.SDK_INT >= 34) resolveOnce(service) else oneAtATime.withLock { resolveOnce(service) }
        if (answer != null) return answer
        delay(300)
    }
    Log.w("Clippond", "no answer from a ${service.serviceType}")
    return null
}

@Suppress("DEPRECATION") // What replaces it needs Android 14.
private suspend fun NsdManager.resolveOnce(service: NsdServiceInfo): NsdServiceInfo? {
    val resolved = CompletableDeferred<NsdServiceInfo?>()
    val listener = object : NsdManager.ResolveListener {
        override fun onServiceResolved(info: NsdServiceInfo) {
            resolved.complete(info)
        }
        override fun onResolveFailed(info: NsdServiceInfo, error: Int) {
            Log.w("Clippond", "resolving a ${service.serviceType} failed: $error")
            resolved.complete(null)
        }
    }
    resolveService(service, Runnable::run, listener)
    try {
        return withTimeoutOrNull(3000) { resolved.await() }
    } finally {
        if (!resolved.isCompleted && Build.VERSION.SDK_INT >= 34) {
            try {
                stopServiceResolution(listener)
            } catch (_: IllegalArgumentException) {
                // It answered just now.
            }
        }
    }
}

@Suppress("DEPRECATION")
fun NsdServiceInfo.addresses(): List<InetAddress> =
    if (Build.VERSION.SDK_INT >= 34) hostAddresses else listOfNotNull(host)
