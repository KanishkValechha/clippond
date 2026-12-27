package app.clippond.sync

import android.app.Notification
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.Intent.FLAG_ACTIVITY_NEW_TASK
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import app.clippond.MainActivity
import app.clippond.R
import app.clippond.send.SendClipboardActivity
import app.clippond.ui.Words

/** The one notification. It is quiet and never claims more than the devices do. */
class SyncNotification(private val context: Context) {
    data class Content(val title: String, val running: Boolean = false, val paused: Boolean = false)

    private val words = Words(context.resources)
    private val manager = NotificationManagerCompat.from(context)

    init {
        manager.createNotificationChannel(
            NotificationChannelCompat.Builder(CHANNEL, NotificationManagerCompat.IMPORTANCE_LOW)
                .setName(context.getString(R.string.channel_connection))
                .setShowBadge(false)
                .build()
        )
    }

    fun content(state: SyncState) = when (state) {
        is SyncState.Running -> Content(
            title = words.summary(state.view),
            running = true,
            paused = state.view.paused,
        )
        is SyncState.Broken -> Content(words.broken(state.damagedKey))
        SyncState.Starting -> Content(context.getString(R.string.starting))
    }

    fun build(state: SyncState) = build(content(state))

    fun show(content: Content) {
        // Without the permission Android hides it, and the service still runs.
        if (manager.areNotificationsEnabled()) manager.notify(ID, build(content))
    }

    private fun build(content: Content): Notification {
        val builder = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_clippond)
            .setContentTitle(content.title)
            .setContentIntent(activity(Intent(context, MainActivity::class.java).addFlags(FLAG_ACTIVITY_NEW_TASK)))
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setShowWhen(false)
        when {
            !content.running -> Unit
            content.paused -> {
                builder.addAction(0, context.getString(R.string.resume), service(SyncService.ACTION_RESUME))
            }
            else -> {
                val send = activity(SendClipboardActivity.intent(context))
                builder.addAction(0, context.getString(R.string.send_clipboard), send)
                builder.addAction(0, context.getString(R.string.pause), service(SyncService.ACTION_PAUSE))
            }
        }
        return builder.build()
    }

    private fun activity(target: Intent) =
        PendingIntent.getActivity(context, 0, target, PendingIntent.FLAG_IMMUTABLE)

    private fun service(action: String) = PendingIntent.getService(
        context,
        0,
        Intent(context, SyncService::class.java).setAction(action),
        PendingIntent.FLAG_IMMUTABLE,
    )

    companion object {
        const val ID = 20
        private const val CHANNEL = "connection"
    }
}
