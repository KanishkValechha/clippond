package app.clippond.sync

import android.content.Context
import android.os.Build
import android.provider.Settings
import app.clippond.clipboard.PhoneClipboard
import app.clippond.rust.Clippond
import app.clippond.rust.Observer
import app.clippond.rust.Setup
import app.clippond.rust.StartException
import app.clippond.rust.View
import app.clippond.rust.Way
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

sealed interface SyncState {
    data object Starting : SyncState

    /** The engine can't start, so nothing works. */
    data class Broken(val damagedKey: Boolean) : SyncState

    data class Running(val view: View) : SyncState

    /** Somebody to stay connected to. */
    val hasDevices get() = this is Running && view.devices.isNotEmpty()
}

/** A clip that is on the clipboard for certain, there or here. */
data class Arrival(val device: String, val way: Way)

/** The one place that starts the Rust engine. It runs as long as the process. */
class SyncEngine(
    private val context: Context,
    private val clipboard: PhoneClipboard,
    private val scope: CoroutineScope,
) : Observer {
    private val _state = MutableStateFlow<SyncState>(SyncState.Starting)
    val state = _state.asStateFlow()

    private val _arrivals =
        MutableSharedFlow<Arrival>(extraBufferCapacity = 16, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    val arrivals = _arrivals.asSharedFlow()

    private val core = CompletableDeferred<Clippond>()
    private val starting = AtomicBoolean()

    /** Also tries again if it could not start before. */
    fun start() {
        if (!starting.compareAndSet(false, true)) return
        _state.value = SyncState.Starting
        scope.launch(Dispatchers.IO) {
            val setup = Setup(
                folder = context.noBackupFilesDir.resolve("profile").path,
                images = clipboard.images.path,
                deviceName = deviceName(),
                marker = clipboard.lastMarker(),
            )
            try {
                core.complete(Clippond.start(setup, clipboard, this@SyncEngine))
            } catch (e: StartException) {
                _state.value = SyncState.Broken(damagedKey = e is StartException.DamagedKey)
                starting.set(false)
            }
        }
    }

    /** Waits until the engine runs, which is for ever if it can't start. */
    suspend fun running(): Clippond = core.await()

    /** Whether a clip is on its way, so that ending the app would break it off. */
    suspend fun isBusy() = core.isCompleted && running().isBusy()

    /** Does this once the engine runs, in the order asked. */
    fun tell(command: Clippond.() -> Unit) {
        scope.launch(Dispatchers.Main.immediate) { running().command() }
    }

    override fun viewChanged(view: View) {
        _state.value = SyncState.Running(view)
    }

    override fun arrived(device: String, way: Way) {
        _arrivals.tryEmit(Arrival(device, way))
    }

    private fun deviceName(): String =
        Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME) ?: Build.MODEL
}
