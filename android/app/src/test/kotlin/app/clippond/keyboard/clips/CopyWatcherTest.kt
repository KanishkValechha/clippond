package app.clippond.keyboard.clips

import android.app.Application
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.graphics.Bitmap
import android.graphics.Color
import android.net.Uri
import android.os.Looper
import android.os.PersistableBundle
import android.os.SystemClock
import androidx.test.core.app.ApplicationProvider.getApplicationContext
import app.clippond.clipboard.PhoneClipboard
import app.clippond.device
import app.clippond.keyboard.settings.KeepFor
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.rust.ClipContent
import app.clippond.rust.ClipKind
import app.clippond.rust.Copied
import app.clippond.rust.LastClip
import app.clippond.sync.SyncState
import app.clippond.view
import java.io.File
import java.util.Collections
import java.util.concurrent.CountDownLatch
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

/** Uses Robolectric's pretend clipboard. */
@RunWith(RobolectricTestRunner::class)
class CopyWatcherTest {
    private val context = getApplicationContext<Application>()
    private val manager = context.getSystemService(ClipboardManager::class.java)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val clipboard = PhoneClipboard(context)
    private val history = ClipHistory(context, { KeepFor.MONTH })
    private val settings = MutableStateFlow(KeyboardSettings())
    private val sync = MutableStateFlow<SyncState>(SyncState.Starting)
    private val sent: MutableList<Copied> = Collections.synchronizedList(mutableListOf<Copied>())
    private var stopped = 0
    private var lastCopy = 0L
    private var engineRuns = CompletableDeferred(Unit)
    private var whileSending: suspend (Copied) -> Unit = {}
    private val watcher = newWatcher()

    private fun newWatcher() = CopyWatcher(context, clipboard, history, settings, { stopped }, sync, scope) { copied, stillWanted ->
        engineRuns.await()
        if (stillWanted()) {
            // The engine reads the image before it answers.
            assertTrue(copied.image?.let { path -> File(path).exists() } ?: true)
            whileSending(copied)
            sent += copied
        }
    }

    @Before
    fun start() {
        SystemClock.setCurrentTimeMillis(System.currentTimeMillis())
        watcher.start()
        until("watching") { clipboard.onWritten != null }
    }

    @After
    fun end() = scope.cancel()

    private fun until(what: String, happened: () -> Boolean) {
        repeat(500) {
            shadowOf(Looper.getMainLooper()).idle()
            if (happened()) return
            Thread.sleep(10)
        }
        throw AssertionError("$what did not happen")
    }

    /** Long enough for something to happen that should not. */
    private fun settle() = repeat(20) {
        shadowOf(Looper.getMainLooper()).idle()
        Thread.sleep(10)
    }

    private fun kept() = runBlocking { history.page(Filter.ALL, "", 0, 99) }
    private fun texts() = kept().map { it.start }
    private fun copy(text: String) = copy(ClipData.newPlainText("", text))

    private fun copy(clip: ClipData) {
        // Copies are told apart by their time, and here it stands still.
        SystemClock.setCurrentTimeMillis(System.currentTimeMillis().coerceAtLeast(lastCopy + 1))
        lastCopy = System.currentTimeMillis()
        manager.setPrimaryClip(clip)
    }

    private fun copyImage(file: File, name: String) {
        val uri = Uri.parse("content://pictures/$name")
        shadowOf(context.contentResolver).registerInputStreamSupplier(uri) { file.inputStream() }
        manager.setPrimaryClip(ClipData("", arrayOf("image/*"), ClipData.Item(uri)))
    }

    @Test
    fun `a copy is kept and sent`() {
        copy("hello")
        until("sending") { sent.singleOrNull()?.text == "hello" }
        until("keeping") { texts() == listOf("hello") }
    }

    @Test
    fun `an event that comes twice counts once`() {
        copy("hello")
        until("sending") { sent.size == 1 }
        // The same clip with the same time, as Android does once it has looked for links.
        copyAgain()
        settle()
        assertEquals(1, sent.size)
    }

    private fun copyAgain() {
        val clip = manager.primaryClip!!
        val time = clip.description.timestamp
        manager.setPrimaryClip(clip)
        manager.primaryClip!!.description.let { if (it.timestamp != time) setTime(it, time) }
    }

    private fun setTime(d: ClipDescription, time: Long) {
        ClipDescription::class.java.getMethod("setTimestamp", Long::class.java).invoke(d, time)
    }

    @Test
    fun `no text is lost when several come at once`() {
        repeat(20) {
            copy("number $it")
            shadowOf(Looper.getMainLooper()).idle()
            until("reading $it") { sent.any { c -> c.text == "number $it" } }
        }
        until("keeping") { texts().size == 20 }
        assertEquals(List(20) { "number $it" }, sent.map { it.text })
    }

    @Test
    fun `what is sensitive goes nowhere`() {
        manager.setPrimaryClip(ClipData.newPlainText("", "a made-up password").apply {
            description.extras = PersistableBundle().apply { putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true) }
        })
        settle()
        assertEquals(0, sent.size)
        assertEquals(0, kept().size)
    }

    @Test
    fun `settings decide what happens to a copy`() {
        settings.value = KeyboardSettings(sendCopies = false)
        copy("only kept")
        until("keeping") { texts() == listOf("only kept") }
        settings.value = KeyboardSettings(keepClips = false)
        copy("only sent")
        until("sending") { sent.size == 1 }
        settings.value = KeyboardSettings(private = true)
        copy("private")
        until("sending") { sent.size == 2 }
        settle()
        assertEquals(listOf("only sent", "private"), sent.map { it.text })
        assertEquals(listOf("only kept"), texts())
    }

    @Test
    fun `an image is kept as it is and sent as a PNG`() {
        val photo = picture(format = Bitmap.CompressFormat.JPEG)
        copyImage(photo, "photo")
        until("sending") { sent.size == 1 }
        until("keeping") { kept().size == 1 }
        assertEquals("image/jpeg", kept().single().image!!.mime)
        settle()
        assertEquals(emptyList<String>(), context.cacheDir.resolve("sending").list().orEmpty().toList())
    }

    @Test
    fun `an image that was overtaken is kept but not sent`() {
        copyImage(picture(Color.RED, 3000, 3000, Bitmap.CompressFormat.JPEG), "large")
        shadowOf(Looper.getMainLooper()).idle()
        until("reading") { context.cacheDir.resolve("sending").list().orEmpty().isNotEmpty() }
        copy("newer")
        until("keeping both") { kept().size == 2 }
        settle()
        assertEquals("newer", sent.last().text)
    }

    @Test
    fun `a clip from another device is kept with its name and not sent back`() {
        clipboard.write(ClipContent("from the Mac", null, null), "abc")
        until("keeping") { kept().singleOrNull()?.device == "" }
        val mac = device("MacBook Air")
        val last = LastClip("abc", ClipKind.TEXT, null, null, mac.id, emptyMap(), "from the Mac")
        sync.value = SyncState.Running(view(mac, last = last))
        until("naming") { kept().single().device == "MacBook Air" }
        settle()
        assertEquals(0, sent.size)
    }

    @Test
    fun `what was copied before the start is kept but not sent, and only once`() {
        watcher.stop()
        until("stopping") { clipboard.onWritten == null }
        copy("while we were gone")
        settle()
        assertEquals(0, kept().size)
        watcher.start()
        until("keeping") { texts() == listOf("while we were gone") }
        runBlocking { history.clear(keepPinned = false) }
        // Another process.
        watcher.stop()
        until("stopping") { clipboard.onWritten == null }
        newWatcher().start()
        settle()
        assertEquals(0, kept().size)
        assertEquals(0, sent.size)
    }

    @Test
    fun `a text waits for the image before it, so that it stays the newest`() {
        val engine = CompletableDeferred<Unit>()
        var asked = false
        whileSending = { if (it.image != null) { asked = true; engine.await() } }
        copyImage(picture(), "slow")
        until("sending the image") { asked }
        copy("newer")
        settle()
        assertEquals(0, sent.size)
        engine.complete(Unit)
        until("sending both") { sent.size == 2 }
        assertEquals("newer", sent.last().text)
    }

    @Test
    fun `turning sending off stops what still waits, also if it is turned on again`() {
        engineRuns = CompletableDeferred()
        copy("one")
        copy("two")
        settle()
        stopped++
        engineRuns.complete(Unit)
        settle()
        copy("three")
        until("sending") { sent.isNotEmpty() }
        assertEquals(listOf("three"), sent.map { it.text })
    }

    @Test
    fun `what was copied with sending off stays here, even if it is read after that`() {
        val goesOn = CountDownLatch(1)
        // Reading this one takes long, and the next has to wait for it.
        val slow = object : CharSequence by "slow" {
            override fun toString() = "slow".also { goesOn.await() }
        }
        settings.value = KeyboardSettings(sendCopies = false)
        copy(ClipData.newPlainText("", slow))
        settle()
        copy("not to be sent")
        settle()
        settings.value = KeyboardSettings()
        // Android tells of it a second time once it has looked for links in it.
        copyAgain()
        goesOn.countDown()
        until("keeping") { "not to be sent" in texts() }
        settle()
        assertEquals(0, sent.size)
    }

    @Test
    fun `what was erased doesn't come back because it is still on the clipboard`() {
        watcher.stop()
        settle()
        copy("copied with another keyboard")
        settle()
        runBlocking { history.eraseAll() }
        watcher.start()
        settle()
        assertEquals(emptyList<String>(), texts())
    }

    @Test
    fun `a copy that wasn't read yet when the keyboard starts again is still sent`() {
        val goesOn = CountDownLatch(1)
        val slow = object : CharSequence by "slow" {
            override fun toString() = "slow".also { goesOn.await() }
        }
        copy(ClipData.newPlainText("", slow))
        settle()
        copy("still to be sent")
        settle()
        watcher.stop()
        watcher.start()
        settle()
        goesOn.countDown()
        until("sending") { "still to be sent" in sent.map { it.text } }
        settle()
        assertEquals(1, sent.count { it.text == "still to be sent" })
    }

    @Test
    fun `a slow picture from before the keyboard was changed doesn't come after a newer copy`() {
        val uri = Uri.parse("content://pictures/slow")
        val file = picture()
        val goesOn = CountDownLatch(1)
        var reading = false
        shadowOf(context.contentResolver).registerInputStreamSupplier(uri) {
            reading = true
            goesOn.await()
            file.inputStream()
        }
        manager.setPrimaryClip(ClipData("", arrayOf("image/*"), ClipData.Item(uri)))
        until("reading") { reading }
        watcher.stop()
        until("the end") { clipboard.onWritten == null }
        watcher.start()
        until("watching") { clipboard.onWritten != null }
        copy("newer")
        until("sending") { sent.isNotEmpty() }
        goesOn.countDown()
        until("keeping") { kept().size == 2 }
        settle()
        assertEquals(listOf("newer"), sent.map { it.text })
    }

    @Test
    fun `a picture that the other app still hands over doesn't come after erasing everything`() {
        val erased = CountDownLatch(1)
        val file = picture()
        val uri = Uri.parse("content://pictures/slow")
        var reading = false
        shadowOf(context.contentResolver).registerInputStreamSupplier(uri) {
            reading = true
            erased.await()
            file.inputStream()
        }
        manager.setPrimaryClip(ClipData("", arrayOf("image/*"), ClipData.Item(uri)))
        until("reading") { reading }
        runBlocking { history.eraseAll() }
        erased.countDown()
        until("sending") { sent.size == 1 }
        settle()
        assertEquals(0, kept().size)
    }

    @Test
    fun `what a panel puts there for pasting is no copy`() {
        clipboard.put("an old clip", isNew = false)
        settle()
        assertEquals(0, sent.size)
        assertEquals(0, kept().size)
    }
}
