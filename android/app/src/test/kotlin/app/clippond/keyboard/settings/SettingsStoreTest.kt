package app.clippond.keyboard.settings

import android.content.Context
import android.content.Intent
import android.os.LocaleList
import android.os.UserManager
import app.clippond.keyboard.keys.Language
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.shadows.ShadowLooper

@RunWith(RobolectricTestRunner::class)
class SettingsStoreTest {
    private val context = RuntimeEnvironment.getApplication()
    private val user = shadowOf(context.getSystemService(UserManager::class.java))

    @Test
    fun `starts with the language of the phone`() {
        assertEquals(listOf(Language.ENGLISH), SettingsStore(context).now.value.languages)
    }

    @Test
    fun `keeps what was set`() {
        SettingsStore(context).change { copy(theme = Theme.BLACK, shortcuts = mapOf("omw" to "On my way!")) }
        val now = SettingsStore(context).now.value
        assertEquals(Theme.BLACK, now.theme)
        assertEquals(mapOf("omw" to "On my way!"), now.shortcuts)
    }

    @Test
    fun `settings from before space could be held keep what was chosen`() {
        context.createDeviceProtectedStorageContext().getSharedPreferences("keyboard", Context.MODE_PRIVATE).edit()
            .putString("settings", """{"slideOnSpace":false,"languages":["GERMAN"]}""").commit()
        val now = SettingsStore(context).now.value
        assertEquals(KeyboardSettings(languages = listOf(Language.GERMAN), slideOnSpace = false), now)
        assertEquals(HoldSpace.CURSOR, now.holdSpace)
    }

    @Test
    fun `shortcuts wait for the first unlock`() {
        SettingsStore(context).change { copy(numberRow = true, shortcuts = mapOf("adr" to "1 Some Street")) }
        user.setUserUnlocked(false)
        val store = SettingsStore(context)
        assertEquals(true, store.now.value.numberRow)
        assertEquals(emptyMap<String, String>(), store.now.value.shortcuts)
        store.change { copy(sound = true) }

        user.setUserUnlocked(true)
        context.sendBroadcast(Intent(Intent.ACTION_USER_UNLOCKED))
        ShadowLooper.idleMainLooper()
        assertEquals(mapOf("adr" to "1 Some Street"), store.now.value.shortcuts)
        assertEquals(true, store.now.value.sound)
    }

    @Test
    fun `storage that is open before the unlock never holds a shortcut`() {
        SettingsStore(context).change { copy(shortcuts = mapOf("adr" to "1 Some Street")) }
        val open = context.createDeviceProtectedStorageContext().getSharedPreferences("keyboard", Context.MODE_PRIVATE)
        assertFalse(open.getString("settings", "")!!.contains("Some Street"))
    }

    @Test
    fun `Hinglish is never turned on by itself, but brings English words along`() {
        LocaleList.setDefault(LocaleList.forLanguageTags("hi-IN,hi-Latn-IN"))
        try {
            assertEquals(listOf(Language.ENGLISH), SettingsStore(context).now.value.languages)
        } finally {
            LocaleList.setDefault(LocaleList.forLanguageTags("en-US"))
        }
        val hinglish = KeyboardSettings(languages = listOf(Language.HINGLISH), mixLanguages = false)
        assertEquals(listOf(Language.HINGLISH, Language.ENGLISH), hinglish.wordLanguages())
        val german = KeyboardSettings(languages = listOf(Language.GERMAN, Language.HINGLISH))
        assertEquals(listOf(Language.GERMAN, Language.HINGLISH, Language.ENGLISH), german.wordLanguages())
        assertEquals(listOf(Language.GERMAN), german.copy(mixLanguages = false).wordLanguages())
    }

    @Test
    fun `Hinglish comes first in the list of languages to add in India`() {
        val chosen = listOf(Language.ENGLISH)
        assertEquals(Language.HINGLISH, moreLanguages(chosen, LocaleList.forLanguageTags("en-IN")).first())
        assertEquals(Language.SPANISH, moreLanguages(chosen, LocaleList.forLanguageTags("en-US")).first())
        assertFalse(Language.HINGLISH in moreLanguages(chosen + Language.HINGLISH, LocaleList.forLanguageTags("hi-IN")))
    }

    @Test
    fun `counts each time that sending is turned off`() {
        val store = SettingsStore(context)
        for (on in listOf(true, false, false, true, false)) store.change { copy(sendCopies = on) }
        assertEquals(2, store.timesSendingStopped)
    }

    @Test
    fun `a reset leaves clips, privacy and shortcuts alone`() {
        val store = SettingsStore(context)
        val kept = KeyboardSettings(
            languages = listOf(Language.ENGLISH),
            shortcuts = mapOf("omw" to "On my way!"),
            sendCopies = false, keepClips = false, keepFor = KeepFor.ALWAYS, learn = false, private = true,
        )
        store.change { kept.copy(theme = Theme.DARK, height = 120, tools = emptyList()) }
        store.reset()
        assertEquals(kept, store.now.value)
    }
}
