package app.clippond.setup

import android.content.Context
import android.content.Intent
import android.os.SystemClock
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.core.net.toUri

/**
 * Asks for a permission. After two refusals Android answers by itself, at once and
 * without a question. Then this opens `settings` instead.
 */
@Composable
fun askPermission(permission: String, settings: Intent, onAnswer: () -> Unit): () -> Unit {
    var askedAt by remember { mutableLongStateOf(0) }
    val open = rememberLauncherForActivityResult(StartActivityForResult()) { onAnswer() }
    val ask = rememberLauncherForActivityResult(RequestPermission()) { granted ->
        val wasShown = SystemClock.elapsedRealtime() - askedAt > NO_QUESTION_MS
        if (granted || wasShown) onAnswer() else open.launch(settings)
    }
    return {
        askedAt = SystemClock.elapsedRealtime()
        ask.launch(permission)
    }
}

fun notificationSettings(context: Context): Intent = Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
    .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)

fun appSettings(context: Context) =
    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, "package:${context.packageName}".toUri())

/** Nobody reads and answers a question faster. */
private const val NO_QUESTION_MS = 400
