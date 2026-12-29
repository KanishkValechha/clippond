package app.clippond.update

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import app.clippond.BuildConfig
import app.clippond.MainActivity
import app.clippond.R

/** Says without a sound that there is a new version, or that one has come. */
class UpdateNotification(private val context: Context) {
    private val manager = NotificationManagerCompat.from(context)

    init {
        manager.createNotificationChannel(
            NotificationChannelCompat.Builder(CHANNEL, NotificationManagerCompat.IMPORTANCE_LOW)
                .setName(context.getString(R.string.channel_updates))
                .setShowBadge(false)
                .build()
        )
    }

    /** Whether it could be shown, here and below. */
    fun offers(version: String) =
        show(context.getString(R.string.update_out, version), context.getString(R.string.update_open))

    fun wasUpdated() = show(context.getString(R.string.update_was_updated, BuildConfig.VERSION_NAME), null)

    fun clear() = manager.cancel(ID)

    private fun show(title: String, text: String?): Boolean {
        if (!manager.areNotificationsEnabled()) return false
        val open = Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val notification = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_clippond)
            .setContentTitle(title)
            .setContentText(text)
            .setContentIntent(PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE))
            .setAutoCancel(true)
            .build()
        manager.notify(ID, notification)
        return true
    }

    private companion object {
        const val ID = 21
        const val CHANNEL = "updates"
    }
}
