package app.clippond.setup

import android.Manifest.permission.POST_NOTIFICATIONS
import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.compose.material3.HorizontalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.core.app.NotificationManagerCompat
import androidx.core.net.toUri
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import app.clippond.R
import app.clippond.app
import app.clippond.sync.SyncService
import app.clippond.ui.Card
import app.clippond.ui.Offer

/** What the app would like to be allowed, and is not yet. Nothing here is needed to sync. */
@Composable
fun Permissions() {
    val context = LocalContext.current
    var missing by remember { mutableStateOf(Missing.of(context)) }
    val look = { missing = Missing.of(context) }
    // The user may also change it in Android's settings and come back.
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { look() }
    val open = rememberLauncherForActivityResult(StartActivityForResult()) { look() }
    val askToNotify = askPermission(POST_NOTIFICATIONS, notificationSettings(context)) {
        look()
        // It shows its notification again.
        if (context.app.engine.state.value.hasDevices) SyncService.start(context)
    }

    if (!missing.any) return
    Card {
        if (missing.notifications) {
            Offer(
                R.string.allow_notifications,
                stringResource(R.string.allow_notifications_text),
                R.string.allow,
                askToNotify,
            )
        }
        if (missing.notifications && missing.background) HorizontalDivider()
        if (missing.background) {
            Offer(
                R.string.allow_background,
                stringResource(R.string.allow_background_text),
                R.string.allow,
            ) {
                open.launch(backgroundQuestion(context))
            }
        }
    }
}

private data class Missing(val notifications: Boolean, val background: Boolean) {
    val any get() = notifications || background

    companion object {
        fun of(context: Context) = Missing(
            notifications = !NotificationManagerCompat.from(context).areNotificationsEnabled(),
            background = !context.getSystemService(PowerManager::class.java)
                .isIgnoringBatteryOptimizations(context.packageName),
        )
    }
}

// Allowed for apps that keep companion devices in sync.
@SuppressLint("BatteryLife")
private fun backgroundQuestion(context: Context) =
    Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, "package:${context.packageName}".toUri())
