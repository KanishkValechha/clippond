package app.clippond.keyboard.typing

import android.content.Context
import android.inputmethodservice.InputMethodService
import android.view.inputmethod.InputMethodInfo
import android.view.inputmethod.InputMethodManager
import android.view.inputmethod.InputMethodSubtype

/** The phone's own voice typing, which is a keyboard to Android. Without one, there is none. */
class VoiceTyping(context: Context) {
    private val manager = context.getSystemService(InputMethodManager::class.java)

    private fun find(): Pair<InputMethodInfo, InputMethodSubtype>? =
        manager.enabledInputMethodList.firstNotNullOfOrNull { keyboard ->
            manager.getEnabledInputMethodSubtypeList(keyboard, true)
                .firstOrNull { it.mode == "voice" }
                ?.let { keyboard to it }
        }

    /** False if there is none. It comes back to us by itself. */
    fun start(service: InputMethodService): Boolean {
        val (keyboard, subtype) = find() ?: return false
        service.switchInputMethod(keyboard.id, subtype)
        return true
    }
}
