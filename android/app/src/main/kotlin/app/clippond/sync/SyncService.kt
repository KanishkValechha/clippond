package app.clippond.sync

import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.LifecycleService
import androidx.lifecycle.lifecycleScope
import app.clippond.app
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/** Keeps the process alive while a device is paired, and says how things stand. */
class SyncService : LifecycleService() {
    private val notification by lazy { SyncNotification(this) }

    override fun onCreate() {
        super.onCreate()
        val engine = app.engine
        ServiceCompat.startForeground(
            this,
            SyncNotification.ID,
            notification.build(engine.state.value),
            FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE,
        )
        lifecycleScope.launch {
            engine.state.map(notification::content).distinctUntilChanged().collect(notification::show)
        }
        lifecycleScope.launch {
            engine.state.first { it is SyncState.Running && it.view.devices.isEmpty() }
            app.clipboard.forgetImages()
            stopSelf()
        }
        lifecycleScope.launch { SleepWithScreen(this@SyncService, engine).run() }
        lifecycleScope.launch { NetworkWatcher(this@SyncService, engine).run() }
        lifecycleScope.launch { DeviceFinder(this@SyncService, engine).run() }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        super.onStartCommand(intent, flags, startId)
        when (intent?.action) {
            ACTION_PAUSE -> app.engine.tell { setPaused(true) }
            ACTION_RESUME -> app.engine.tell { setPaused(false) }
            // The user may have allowed notifications only now.
            else -> app.engine.state.value.let { if (it.hasDevices) notification.show(notification.content(it)) }
        }
        return START_STICKY
    }

    companion object {
        const val ACTION_PAUSE = "app.clippond.PAUSE"
        const val ACTION_RESUME = "app.clippond.RESUME"

        /** Only from something the user sees, or Android refuses. */
        fun start(context: Context) {
            ContextCompat.startForegroundService(context, Intent(context, SyncService::class.java))
        }
    }
}
