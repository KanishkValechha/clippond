package app.clippond

import android.app.Application
import android.content.Context
import app.clippond.clipboard.ImageFiles
import app.clippond.clipboard.PhoneClipboard
import app.clippond.sync.SyncEngine
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/** Holds what lives as long as the process. */
class ClippondApp : Application() {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    val clipboard by lazy { PhoneClipboard(this) }
    val engine by lazy { SyncEngine(this, clipboard, scope) }

    override fun onCreate() {
        super.onCreate()
        val now = System.currentTimeMillis()
        scope.launch(Dispatchers.IO) { ImageFiles(this@ClippondApp).deleteOlderThan(now) }
        engine.start()
    }
}

val Context.app: ClippondApp
    get() = applicationContext as ClippondApp
