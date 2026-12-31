package app.clippond.keyboard.settings

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.SharedPreferences
import android.os.LocaleList
import android.os.UserManager
import androidx.core.content.ContextCompat
import androidx.core.content.edit
import app.clippond.keyboard.keys.Language
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.getAndUpdate
import kotlinx.coroutines.flow.update
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.Json

/**
 * Keeps the settings where the keyboard can read them before the phone is first
 * unlocked, as it types the password there. They hold nothing private but shortcuts,
 * which are kept apart and come once the phone is unlocked.
 */
class SettingsStore(private val context: Context) {
    private val prefs = context.createDeviceProtectedStorageContext().prefs()
    /** Null until the phone is unlocked. */
    private var privatePrefs: SharedPreferences? = null
    private val _now = MutableStateFlow(read())
    val now = _now.asStateFlow()

    /** So that a copy that still waits doesn't go out, even if sending is on again by then. */
    @Volatile var timesSendingStopped = 0
        private set

    init {
        if (context.getSystemService(UserManager::class.java).isUserUnlocked) readShortcuts() else waitForUnlock()
    }

    fun change(how: KeyboardSettings.() -> KeyboardSettings) {
        val before = _now.getAndUpdate(how)
        if (before.sendCopies && !_now.value.sendCopies) timesSendingStopped++
        save()
    }

    /** What decides about clips and privacy stays, as do the shortcuts and themes, which the user made. */
    fun reset() = change {
        KeyboardSettings(
            languages = ofPhone(),
            shortcuts = shortcuts,
            ownThemes = ownThemes,
            learn = learn,
            private = private,
            sendCopies = sendCopies,
            keepClips = keepClips,
            keepImages = keepImages,
            keepFor = keepFor,
            offerCopied = offerCopied,
        )
    }

    private fun save() {
        val settings = _now.value
        prefs.edit { putString(KEY, format.encodeToString(settings.copy(shortcuts = emptyMap()))) }
        privatePrefs?.edit { putString(SHORTCUTS, format.encodeToString(settings.shortcuts)) }
    }

    private fun read(): KeyboardSettings {
        val settings = prefs.decode<KeyboardSettings>(KEY) ?: KeyboardSettings()
        return if (settings.languages.isEmpty()) settings.copy(languages = ofPhone()) else settings
    }

    private fun readShortcuts() {
        val prefs = context.prefs()
        privatePrefs = prefs
        val shortcuts = prefs.decode<Map<String, String>>(SHORTCUTS) ?: return
        _now.update { it.copy(shortcuts = shortcuts) }
    }

    private fun waitForUnlock() {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                context.unregisterReceiver(this)
                readShortcuts()
            }
        }
        val unlocked = IntentFilter(Intent.ACTION_USER_UNLOCKED)
        ContextCompat.registerReceiver(context, receiver, unlocked, ContextCompat.RECEIVER_NOT_EXPORTED)
    }

    private fun Context.prefs() = getSharedPreferences("keyboard", Context.MODE_PRIVATE)

    private inline fun <reified T> SharedPreferences.decode(key: String): T? = try {
        getString(key, null)?.let { format.decodeFromString<T>(it) }
    } catch (_: SerializationException) {
        null
    }

    private fun ofPhone(): List<Language> {
        val locales = LocaleList.getDefault()
        val spoken = List(locales.size()) { locales[it] }.mapNotNull { Language.of(it) }.distinct()
        return spoken.ifEmpty { listOf(Language.ENGLISH) }
    }

    private companion object {
        const val KEY = "settings"
        const val SHORTCUTS = "shortcuts"
        // A newer or older version may know other settings.
        val format = Json { ignoreUnknownKeys = true; coerceInputValues = true }
    }
}
