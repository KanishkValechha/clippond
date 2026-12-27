package app.clippond.keyboard.setup

import android.provider.Settings
import android.view.inputmethod.InputMethodInfo
import android.view.inputmethod.InputMethodManager
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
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
    private val ours = KeyboardStatus.service(context)

    private fun turnOn(on: Boolean) {
        val list = if (on) listOf(InputMethodInfo(ours.packageName, ours.className, "Clippond", null)) else emptyList()
        shadowOf(context.getSystemService(InputMethodManager::class.java)).setEnabledInputMethodInfoList(list)
    }

    private fun choose(keyboard: String) {
        Settings.Secure.putString(context.contentResolver, Settings.Secure.DEFAULT_INPUT_METHOD, keyboard)
    }

    private fun test(body: suspend TestScope.(KeyboardSetup) -> Unit) = runTest(UnconfinedTestDispatcher()) {
        body(KeyboardSetup(context, running, backgroundScope))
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
        assertEquals(KeyboardOffer.NONE, KeyboardSetup(context, running, backgroundScope).offer.value)
    }

    @Test
    fun `says when another keyboard took its place, also after a restart`() = test { setup ->
        setup.dismiss()
        running.value = true
        assertEquals(KeyboardOffer.NONE, setup.offer.value)
        running.value = false
        assertEquals(KeyboardOffer.SWITCH_BACK, setup.offer.value)
        val later = KeyboardSetup(context, running, backgroundScope)
        assertEquals(KeyboardOffer.SWITCH_BACK, later.offer.value)
        later.dismiss()
        assertEquals(KeyboardOffer.NONE, later.offer.value)
    }
}
