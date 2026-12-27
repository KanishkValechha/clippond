package app.clippond.keyboard.setup

import android.content.ComponentName
import android.content.Context
import android.database.ContentObserver
import android.provider.Settings
import android.view.inputmethod.InputMethodManager
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow

/** `enabled`: turned on in Android's list of keyboards. `chosen`: the one in use. */
data class KeyboardStatus(val enabled: Boolean, val chosen: Boolean) {
    companion object {
        /** `running` is whether our keyboard service runs, which Android does only for the one in use. */
        fun of(context: Context, running: Boolean): KeyboardStatus {
            // HyperOS 3 may name another keyboard than the one in use.
            if (running) return KeyboardStatus(enabled = true, chosen = true)
            val ours = service(context)
            val enabled = context.getSystemService(InputMethodManager::class.java)
                .enabledInputMethodList.any { it.component == ours }
            val inUse = Settings.Secure.getString(context.contentResolver, Settings.Secure.DEFAULT_INPUT_METHOD)
            val chosen = inUse?.let(ComponentName::unflattenFromString) == ours
            return KeyboardStatus(enabled, enabled && chosen)
        }

        fun service(context: Context) = ComponentName(context, "app.clippond.keyboard.KeyboardService")
    }
}

/** Calls when a keyboard is turned on or off, or another one is chosen. */
internal fun Context.keyboardChanges(): Flow<Unit> = callbackFlow {
    val observer = object : ContentObserver(null) {
        override fun onChange(self: Boolean) {
            trySend(Unit)
        }
    }
    listOf(Settings.Secure.DEFAULT_INPUT_METHOD, Settings.Secure.ENABLED_INPUT_METHODS).forEach {
        contentResolver.registerContentObserver(Settings.Secure.getUriFor(it), false, observer)
    }
    awaitClose { contentResolver.unregisterContentObserver(observer) }
}
