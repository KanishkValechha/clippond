package app.clippond.sync

import android.content.Context
import android.content.Intent
import android.os.PowerManager
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.launch

/**
 * Says goodbye when the screen goes off and connects again when it comes on.
 * Nobody pastes on a dark phone, and answering every few seconds would keep it
 * awake all night. The other devices show it as asleep, and the engine asks for
 * what it missed when it is back.
 */
class SleepWithScreen(private val context: Context, private val engine: SyncEngine) {
    private var asleep = false
    private val power = context.getSystemService(PowerManager::class.java)

    suspend fun run(): Unit = coroutineScope {
        launch {
            context.broadcasts(Intent.ACTION_SCREEN_ON, Intent.ACTION_SCREEN_OFF)
                .map { it.action == Intent.ACTION_SCREEN_ON }
                .onStart { if (!power.isInteractive) emit(false) }
                .collectLatest { on -> if (on) wake() else sleepSoon() }
        }
        launch {
            context.broadcasts(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED)
                .map { }
                .onStart { emit(Unit) }
                .collect { engine.running().saveBattery(power.isPowerSaveMode) }
        }
    }

    private suspend fun wake() {
        if (!asleep) return
        asleep = false
        engine.running().wokeUp()
    }

    /** Leaves time for something that was copied just before. */
    private suspend fun sleepSoon() {
        val awake = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "Clippond:goodbye")
        awake.acquire(GRACE_MS + 3000)
        try {
            delay(GRACE_MS)
            val running = engine.running()
            asleep = true
            running.goToSleep()
        } finally {
            if (awake.isHeld) awake.release()
        }
    }

    private companion object {
        const val GRACE_MS = 5000L
    }
}
