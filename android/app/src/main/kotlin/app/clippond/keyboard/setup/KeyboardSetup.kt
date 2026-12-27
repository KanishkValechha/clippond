package app.clippond.keyboard.setup

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.provider.Settings
import android.view.inputmethod.InputMethodManager
import androidx.core.content.edit
import app.clippond.sync.broadcasts
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.flow.stateIn

/** What home says about the keyboard. */
enum class KeyboardOffer { NONE, SET_UP, SWITCH_BACK }

/** Knows whether our keyboard is in use, and whether to offer it. */
class KeyboardSetup(private val context: Context, isRunning: StateFlow<Boolean>, scope: CoroutineScope) {
    private val prefs = context.createDeviceProtectedStorageContext()
        .getSharedPreferences("keyboard-setup", Context.MODE_PRIVATE)
    private val memory = MutableStateFlow(Memory(prefs.getBoolean(USED, false), prefs.getBoolean(DISMISSED, false)))
    private val looks = MutableSharedFlow<Unit>(extraBufferCapacity = 1)

    val status: StateFlow<KeyboardStatus> = merge(
        looks,
        context.keyboardChanges(),
        context.broadcasts(Intent.ACTION_INPUT_METHOD_CHANGED).map {},
    )
        .onStart { emit(Unit) }
        .combine(isRunning) { _, running -> KeyboardStatus.of(context, running).also(::remember) }
        .stateIn(scope, SharingStarted.Eagerly, KeyboardStatus.of(context, isRunning.value))

    val offer: StateFlow<KeyboardOffer> = combine(status, memory, ::offerFor)
        .stateIn(scope, SharingStarted.Eagerly, offerFor(status.value, memory.value))

    /** Android doesn't always say that something changed, so look again when the user comes back. */
    fun look() {
        looks.tryEmit(Unit)
    }

    /** The user doesn't want it, or wants another keyboard now. */
    fun dismiss() = remember(Memory(used = false, dismissed = true))

    /** The list where keyboards are turned on. Some phones have it elsewhere. */
    fun openList(from: Context) {
        try {
            from.startActivity(Intent(Settings.ACTION_INPUT_METHOD_SETTINGS))
        } catch (_: ActivityNotFoundException) {
            from.startActivity(Intent(Settings.ACTION_SETTINGS))
        }
    }

    fun choose() = context.getSystemService(InputMethodManager::class.java).showInputMethodPicker()

    private fun remember(status: KeyboardStatus) {
        if (status.chosen && !memory.value.used) remember(memory.value.copy(used = true))
    }

    private fun remember(new: Memory) {
        memory.value = new
        prefs.edit {
            putBoolean(USED, new.used)
            putBoolean(DISMISSED, new.dismissed)
        }
    }

    private companion object {
        const val USED = "used"
        const val DISMISSED = "dismissed"
    }
}

/** `used`: our keyboard was in use before. */
internal data class Memory(val used: Boolean, val dismissed: Boolean)

internal fun offerFor(status: KeyboardStatus, memory: Memory) = when {
    status.chosen -> KeyboardOffer.NONE
    memory.used -> KeyboardOffer.SWITCH_BACK
    memory.dismissed -> KeyboardOffer.NONE
    else -> KeyboardOffer.SET_UP
}
