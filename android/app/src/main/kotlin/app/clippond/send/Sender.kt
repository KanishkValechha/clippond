package app.clippond.send

import android.app.Activity
import android.util.Log
import android.view.WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE
import android.view.WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
import android.widget.Toast
import androidx.core.app.NotificationManagerCompat
import app.clippond.ClippondApp
import app.clippond.app
import app.clippond.clipboard.TooLarge
import app.clippond.clipboard.readyToSend
import app.clippond.rust.Copied
import app.clippond.rust.NotSent
import app.clippond.rust.SendOutcome
import app.clippond.sync.SyncService
import app.clippond.sync.SyncState
import app.clippond.ui.Words
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Sends what the user asked for, says what became of it, and closes this activity,
 * which nobody can see. `read` runs off the main thread, while it is still open.
 */
fun Activity.sendByHand(read: () -> Copied?) {
    val app = app
    SyncService.start(app)
    app.scope.launch(Dispatchers.Main) {
        val clip = withContext(Dispatchers.IO) { runCatching(read) }
        // Without that permission, Android shows toasts only for the app in front.
        val canToast = NotificationManagerCompat.from(app).areNotificationsEnabled()
        if (canToast) finish() else window.addFlags(FLAG_NOT_TOUCHABLE or FLAG_NOT_FOCUSABLE)
        val said = clip.mapCatching { outcome(app, it) }.getOrElse {
            Log.w("Clippond", "can't send this: ${it.javaClass.simpleName}")
            val why = if (it is TooLarge) SendOutcome.NotSent(NotSent.TOO_LARGE) else SendOutcome.Failed
            Words(app.resources).outcome(why)
        }
        // What went wrong takes longer to read than where it went.
        val time = if (said.length > 40) Toast.LENGTH_LONG else Toast.LENGTH_SHORT
        Toast.makeText(app, said, time).show()
        finish()
    }
}

private suspend fun outcome(app: ClippondApp, read: Copied?): String {
    val words = Words(app.resources)
    if (read == null) return words.nothingToSend()
    val clip = withContext(Dispatchers.IO) { read.readyToSend(app) }
    try {
        val state = app.engine.state.first { it != SyncState.Starting }
        if (state is SyncState.Broken) return words.broken(state.damagedKey)
        return words.outcome(app.engine.running().send(clip))
    } finally {
        // The engine deletes it, unless it never got that far.
        clip.image?.let { File(it).delete() }
    }
}
