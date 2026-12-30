package app.clippond.keyboard.setup

import android.os.LocaleList
import android.provider.Settings
import android.view.inputmethod.InputMethodInfo
import android.view.inputmethod.InputMethodManager
import app.clippond.keyboard.keys.Language
import app.clippond.keyboard.settings.SettingsStore
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf

@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
class KeyboardSetupTest {
    private val context = RuntimeEnvironment.getApplication()
    private val running = MutableStateFlow(false)
    private val settings = SettingsStore(context)
    private val ours = KeyboardStatus.service(context)

    private fun turnOn(on: Boolean) {
        val list = if (on) listOf(InputMethodInfo(ours.packageName, ours.className, "Clippond", null)) else emptyList()
        shadowOf(context.getSystemService(InputMethodManager::class.java)).setEnabledInputMethodInfoList(list)
    }

    private fun choose(keyboard: String) {
        Settings.Secure.putString(context.contentResolver, Settings.Secure.DEFAULT_INPUT_METHOD, keyboard)
    }

    private fun test(body: suspend TestScope.(KeyboardSetup) -> Unit) = runTest(UnconfinedTestDispatcher()) {
        body(KeyboardSetup(context, running, settings, backgroundScope))
    }

    @Test
    fun `follows the two steps`() = test { setup ->
        assertEquals(KeyboardStatus(enabled = false, chosen = false), setup.status.value)
        turnOn(true)
        setup.look()
        assertEquals(KeyboardStatus(enabled = true, chosen = false), setup.status.value)
        choose(ours.flattenToShortString())
        setup.look()
        assertEquals(KeyboardStatus(enabled = true, chosen = true), setup.status.value)
    }

    @Test
    fun `a running keyboard is in use, whatever Android calls the default`() = test { setup ->
        choose("com.example/.OtherKeyboard")
        running.value = true
        assertEquals(KeyboardStatus(enabled = true, chosen = true), setup.status.value)
    }

    @Test
    fun `offers it until the user says no`() = test { setup ->
        assertEquals(KeyboardOffer.SET_UP, setup.offer.value)
        setup.dismiss()
        assertEquals(KeyboardOffer.NONE, setup.offer.value)
        assertEquals(KeyboardOffer.NONE, KeyboardSetup(context, running, settings, backgroundScope).offer.value)
    }

    @Test
    fun `says when another keyboard took its place, also after a restart`() = test { setup ->
        setup.dismiss()
        running.value = true
        assertEquals(KeyboardOffer.NONE, setup.offer.value)
        running.value = false
        assertEquals(KeyboardOffer.SWITCH_BACK, setup.offer.value)
        val later = KeyboardSetup(context, running, settings, backgroundScope)
        assertEquals(KeyboardOffer.SWITCH_BACK, later.offer.value)
        later.dismiss()
        assertEquals(KeyboardOffer.NONE, later.offer.value)
    }

    @After
    fun english() = LocaleList.setDefault(LocaleList.forLanguageTags("en-US"))

    @Test
    fun `offers Hinglish once, on a phone in Hindi that uses the keyboard`() {
        LocaleList.setDefault(LocaleList.forLanguageTags("en-IN,hi-IN"))
        test { setup ->
            assertEquals(KeyboardOffer.SET_UP, setup.offer.value)
            running.value = true
            assertEquals(KeyboardOffer.HINGLISH, setup.offer.value)
            assertEquals(listOf(Language.ENGLISH), settings.now.value.languages)
            setup.answerHinglish()
            assertEquals(KeyboardOffer.NONE, setup.offer.value)
            val later = KeyboardSetup(context, running, settings, backgroundScope)
            assertEquals(KeyboardOffer.NONE, later.offer.value)
            // The rest is as before.
            running.value = false
            assertEquals(KeyboardOffer.SWITCH_BACK, later.offer.value)
        }
    }

    @Test
    fun `Hinglish that was added isn't offered again once it is removed`() {
        LocaleList.setDefault(LocaleList.forLanguageTags("hi-IN"))
        running.value = true
        test { setup ->
            assertEquals(KeyboardOffer.HINGLISH, setup.offer.value)
            setup.addHinglish()
            assertEquals(listOf(Language.ENGLISH, Language.HINGLISH), settings.now.value.languages)
            assertEquals(Language.HINGLISH, settings.now.value.language)
            assertEquals(KeyboardOffer.NONE, setup.offer.value)
            settings.change { copy(languages = languages - Language.HINGLISH) }
            assertEquals(KeyboardOffer.NONE, setup.offer.value)
        }
    }

    @Test
    fun `a phone that is set to Hindi later is asked at the next look`() {
        running.value = true
        test { setup ->
            assertEquals(KeyboardOffer.NONE, setup.offer.value)
            LocaleList.setDefault(LocaleList.forLanguageTags("hi-IN"))
            setup.look()
            assertEquals(KeyboardOffer.HINGLISH, setup.offer.value)
        }
    }

    @Test
    fun `nobody else is asked about Hinglish`() {
        LocaleList.setDefault(LocaleList.forLanguageTags("en-IN"))
        running.value = true
        test { setup -> assertEquals(KeyboardOffer.NONE, setup.offer.value) }
    }
}
