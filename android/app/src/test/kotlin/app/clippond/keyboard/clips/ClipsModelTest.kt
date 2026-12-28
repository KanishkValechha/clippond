package app.clippond.keyboard.clips

import android.app.Application
import android.app.KeyguardManager
import android.content.ClipboardManager
import android.content.Intent
import android.os.Looper
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import androidx.compose.runtime.snapshots.Snapshot
import androidx.core.content.FileProvider
import androidx.test.core.app.ApplicationProvider.getApplicationContext
import app.clippond.clipboard.PhoneClipboard
import app.clippond.clipboard.Picture
import app.clippond.keyboard.panel.PanelSearch
import app.clippond.keyboard.settings.KeepFor
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.sync.SyncState
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

@RunWith(RobolectricTestRunner::class)
class ClipsModelTest {
    private val context = getApplicationContext<Application>()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private val history = ClipHistory(context, { KeepFor.ALWAYS })
    private val settings = MutableStateFlow(KeyboardSettings())
    private val search = PanelSearch()
    private val said = mutableListOf<String>()
    private val field = BaseInputConnection(View(context), true)

    private val host = object : ClipsHost {
        override var connection: InputConnection? = field
        override val editorInfo = EditorInfo()
        override fun say(text: String) { said += text }
        override fun makeSticker(picture: Picture) = Unit
        override fun turnOnHistory() { settings.value = settings.value.copy(keepClips = true) }
    }
    private val model =
        ClipsModel(context, history, PhoneClipboard(context), settings, MutableStateFlow(SyncState.Starting), scope, host)
    private lateinit var panel: Job

    @Before
    fun open() {
        val known = FileProvider::class.java.getDeclaredField("sCache").apply { isAccessible = true }
        (known.get(null) as MutableMap<*, *>).clear()
        runBlocking { repeat(100) { history.addText("clip $it", null, 1L + it) } }
        panel = scope.launch { model.follow(search) }
        until("reading") { shown().size == 60 }
    }

    @After
    fun end() = scope.cancel()

    private fun shown() = model.state.clips.orEmpty()

    private fun until(what: String, happened: () -> Boolean) {
        repeat(500) {
            Snapshot.sendApplyNotifications()
            shadowOf(Looper.getMainLooper()).idle()
            if (happened()) return
            Thread.sleep(10)
        }
        throw AssertionError("$what did not happen")
    }

    @Test
    fun `it reads on, and starts over for a search`() {
        assertEquals("clip 99", shown().first().start)
        model.actions.more()
        until("reading on") { shown().size == 100 && !model.state.hasMore }
        search.start()
        search.text = "CLIP 7"
        until("finding") { shown().size == 19 }
        search.stop()
        until("showing all again") { shown().size == 60 }
        model.actions.filter(Filter.LINKS)
        until("filtering") { model.state.filter == Filter.LINKS && shown().isEmpty() }
    }

    @Test
    fun `a tap types the whole text`() {
        val long = "word ".repeat(200)
        runBlocking { history.addText(long, null, 1000) }
        until("showing") { shown().first().start.startsWith("word") }
        model.actions.paste(shown().first())
        until("pasting") { field.editable.toString() == long }
        until("noting it") { shown().first().pastedAt != null }
    }

    @Test
    fun `a picture that the field doesn't take goes onto the clipboard`() {
        runBlocking { history.addImage(picture(), 1000) }
        until("showing") { shown().first().image != null }
        model.actions.paste(shown().first())
        until("saying so") { said == listOf("This field takes no pictures. It’s on the clipboard now.") }
        val clip = context.getSystemService(ClipboardManager::class.java).primaryClip!!
        assertEquals("image/png", clip.description.getMimeType(0))
        val bytes = context.contentResolver.openInputStream(clip.getItemAt(0).uri)!!.use { it.readBytes() }
        assertEquals(shown().first().image!!.file.length(), bytes.size.toLong())
    }

    @Test
    fun `without a field, a text goes onto the clipboard`() {
        host.connection = null
        model.actions.paste(shown().first())
        until("saying so") { said.size == 1 }
        val manager = context.getSystemService(ClipboardManager::class.java)
        val clip = manager.primaryClip!!
        assertEquals("clip 99", clip.getItemAt(0).text)
        // It is there to be pasted by hand, and no new copy for the other devices.
        assertTrue(PhoneClipboard.stays(clip.description))
        model.actions.copy(shown().first())
        until("copying") { said.size == 2 }
        assertFalse(PhoneClipboard.stays(manager.primaryClipDescription!!))
    }

    @Test
    fun `undo brings back all that was deleted, and closing forgets it`() {
        val (first, second) = shown()
        model.actions.delete(first)
        model.actions.delete(second)
        assertEquals(listOf(first.id, second.id), model.state.deleted)
        assertEquals(58, shown().size)
        until("deleting") { shown().size == 60 && shown().first().start == "clip 97" }
        model.actions.undo()
        until("coming back") { shown().first().start == "clip 99" }

        model.actions.delete(shown().first())
        panel.cancel()
        until("forgetting") { model.state.deleted.isEmpty() }
        runBlocking { history.restore(listOf(first.id)) }
        assertNull(model.state.clips)
        assertEquals("clip 98", runBlocking { history.page(Filter.ALL, "", 0, 1) }.single().start)
    }

    @Test
    fun `turning the history on is said, and the filter stays`() {
        settings.value = KeyboardSettings(keepClips = false)
        model.actions.filter(Filter.LINKS)
        until("showing that it is off") { !model.state.keeps && model.state.filter == Filter.LINKS && shown().isEmpty() }
        model.actions.turnOn()
        assertEquals(listOf("The history is on."), said)
        until("showing that it is on") { model.state.keeps }
        assertEquals(Filter.LINKS, model.state.filter)
    }

    @Test
    fun `in private mode, turning the history on doesn't say that clips are kept`() {
        settings.value = KeyboardSettings(keepClips = false, private = true)
        model.actions.turnOn()
        assertTrue(settings.value.keepClips)
        assertEquals(listOf("Private mode is on. New clips aren’t kept."), said)
    }

    @Test
    fun `nothing shows on the lock screen`() {
        assertTrue(model.state.unlocked)
        panel.cancel()
        shadowOf(context.getSystemService(KeyguardManager::class.java)).setIsDeviceLocked(true)
        scope.launch { model.follow(search) }
        until("closing") { !model.state.unlocked }
    }

    @Test
    fun `sharing hands over what is needed to read it`() {
        runBlocking { history.addImage(picture(), 1000) }
        until("showing") { shown().first().image != null }
        model.actions.share(shown().first())
        var chooser: Intent? = null
        until("asking where to") { chooser = shadowOf(context).nextStartedActivity ?: chooser; chooser != null }
        @Suppress("DEPRECATION") val sent = chooser!!.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)!!
        assertEquals("image/png", sent.type)
        assertEquals(1, sent.clipData!!.itemCount)
    }
}
