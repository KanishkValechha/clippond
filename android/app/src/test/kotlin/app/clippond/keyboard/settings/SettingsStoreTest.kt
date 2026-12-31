package app.clippond.keyboard.settings

import android.content.Context
import android.content.Intent
import android.os.UserManager
import app.clippond.keyboard.keys.Language
import app.clippond.keyboard.look.colorsFor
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
    fun `keeps own themes`() {
        val mine = OwnTheme(3, "Mine", colorsFor(context, KeyboardSettings(theme = Theme.TYPEWRITER)))
        SettingsStore(context).change { copy(ownThemes = listOf(mine), ownTheme = 3) }
        assertEquals(mine, SettingsStore(context).now.value.own)
    }

    @Test
    fun `reads what was saved before there were own themes`() {
        context.createDeviceProtectedStorageContext().getSharedPreferences("keyboard", Context.MODE_PRIVATE).edit()
            .putString("settings", """{"theme":"BLACK","accent":"GREEN","numberRow":true,"languages":["ENGLISH"]}""").commit()
        val now = SettingsStore(context).now.value
        assertEquals(KeyboardSettings(Theme.BLACK, accent = Accent.GREEN, numberRow = true, languages = listOf(Language.ENGLISH)), now)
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
    fun `counts each time that sending is turned off`() {
        val store = SettingsStore(context)
        for (on in listOf(true, false, false, true, false)) store.change { copy(sendCopies = on) }
        assertEquals(2, store.timesSendingStopped)
    }

    @Test
    fun `a reset leaves clips, privacy, shortcuts and own themes alone`() {
        val store = SettingsStore(context)
        val kept = KeyboardSettings(
            languages = listOf(Language.ENGLISH),
            shortcuts = mapOf("omw" to "On my way!"),
            ownThemes = listOf(OwnTheme(1, "Mine", colorsFor(context, KeyboardSettings()))),
            sendCopies = false, keepClips = false, keepFor = KeepFor.ALWAYS, learn = false, private = true,
        )
        store.change { kept.copy(ownTheme = 1, height = 120, tools = emptyList()) }
        store.reset()
        assertEquals(kept, store.now.value)
    }
}
