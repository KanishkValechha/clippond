package app.clippond.keyboard.setup

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.os.LocaleList
import android.provider.Settings
import android.view.inputmethod.InputMethodManager
import androidx.core.content.edit
import app.clippond.keyboard.keys.Language
import app.clippond.keyboard.settings.SettingsStore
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
import kotlinx.coroutines.launch

/** What home says about the keyboard. */
enum class KeyboardOffer { NONE, SET_UP, SWITCH_BACK, HINGLISH }

/** Knows whether our keyboard is in use, and whether to offer it. */
class KeyboardSetup(
    private val context: Context,
    isRunning: StateFlow<Boolean>,
    private val settings: SettingsStore,
    scope: CoroutineScope,
) {
    private val prefs = context.createDeviceProtectedStorageContext()
        .getSharedPreferences("keyboard-setup", Context.MODE_PRIVATE)
    private val memory = MutableStateFlow(
        Memory(prefs.getBoolean(USED, false), prefs.getBoolean(DISMISSED, false), prefs.getBoolean(HINGLISH, false)),
    )
    private val looks = MutableSharedFlow<Unit>(extraBufferCapacity = 1)

    val status: StateFlow<KeyboardStatus> = merge(
        looks,
        context.keyboardChanges(),
        context.broadcasts(Intent.ACTION_INPUT_METHOD_CHANGED).map {},
    )
        .onStart { emit(Unit) }
        .combine(isRunning) { _, running -> KeyboardStatus.of(context, running).also(::remember) }
        .stateIn(scope, SharingStarted.Eagerly, KeyboardStatus.of(context, isRunning.value))

    // The language of the phone may have changed since the last look.
    val offer: StateFlow<KeyboardOffer> = combine(status, memory, looks.onStart { emit(Unit) }) { status, memory, _ ->
        offerFor(status, memory, inHindi())
    }.stateIn(scope, SharingStarted.Eagerly, offerFor(status.value, memory.value, inHindi()))

    init {
        scope.launch { settings.now.collect { if (Language.HINGLISH in it.languages) answerHinglish() } }
    }

    /** Android doesn't always say that something changed, so look again when the user comes back. */
    fun look() {
        looks.tryEmit(Unit)
    }

    /** The user doesn't want it, or wants another keyboard now. */
    fun dismiss() = remember { copy(used = false, dismissed = true) }

    /** Also puts it on the space bar, or it would look as if nothing had happened. */
    fun addHinglish() = settings.change {
        copy(languages = (languages + Language.HINGLISH).distinct(), language = Language.HINGLISH)
    }

    /** The user decided about it, here or in the settings. */
    fun answerHinglish() = remember { copy(hinglish = true) }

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
        if (status.chosen) remember { copy(used = true) }
    }

    /** In turn, or one change could undo another. */
    private fun remember(change: Memory.() -> Memory): Unit = synchronized(prefs) {
        val new = memory.value.change()
        if (new == memory.value) return
        memory.value = new
        prefs.edit {
            putBoolean(USED, new.used)
            putBoolean(DISMISSED, new.dismissed)
            putBoolean(HINGLISH, new.hinglish)
        }
    }

    private companion object {
        const val USED = "used"
        const val DISMISSED = "dismissed"
        const val HINGLISH = "hinglish"
    }
}

/** Whether the phone, or one of the languages it falls back on, is set to Hindi. */
private fun inHindi() = LocaleList.getDefault().let { all -> List(all.size()) { all[it] }.any { it.language == "hi" } }

/** `used`: our keyboard was in use before. `hinglish`: the user has decided about Hinglish. */
internal data class Memory(val used: Boolean, val dismissed: Boolean, val hinglish: Boolean)

internal fun offerFor(status: KeyboardStatus, memory: Memory, inHindi: Boolean) = when {
    status.chosen -> if (inHindi && !memory.hinglish) KeyboardOffer.HINGLISH else KeyboardOffer.NONE
    memory.used -> KeyboardOffer.SWITCH_BACK
    memory.dismissed -> KeyboardOffer.NONE
    else -> KeyboardOffer.SET_UP
}
