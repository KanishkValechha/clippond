package app.clippond.keyboard.clips

import android.app.Application
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteDatabase.OpenParams
import android.graphics.Color
import android.os.UserManager
import androidx.test.core.app.ApplicationProvider.getApplicationContext
import app.clippond.keyboard.settings.KeepFor
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

@RunWith(RobolectricTestRunner::class)
class ClipHistoryTest {
    private val context = getApplicationContext<Application>()
    private val hour = 3_600_000L
    private var now = 1000 * hour
    private var keepFor = KeepFor.MONTH
    private var history = newHistory()

    private fun newHistory() = ClipHistory(context, { keepFor }, { now })
    private val files get() = context.filesDir.resolve("clips").list().orEmpty().toList()

    private suspend fun all(filter: Filter = Filter.ALL, search: String = "") = history.page(filter, search, 0, 9999)
    private suspend fun starts(filter: Filter = Filter.ALL, search: String = "") = all(filter, search).map { it.start }

    @Test
    fun `the same again moves to the top and keeps its pin`() = runBlocking {
        history.addText("one", "<b>one</b>", at = 1 * hour + now)
        history.pin(all().single().id, true)
        history.addText("two", null, at = 2 * hour + now)
        assertEquals(listOf("two", "one"), starts())
        history.addText("one", null, at = 3 * hour + now)
        assertEquals(listOf("one", "two"), starts())
        assertTrue(all().first().pinned)
        assertNull(history.text(all().first().id)!!.html)
    }

    @Test
    fun `search finds every word, whatever the case and accents`() = runBlocking {
        history.addText("Kaffee im Café Zürich", null, now)
        history.addText("100% of_it", null, now + 1)
        assertEquals(listOf("Kaffee im Café Zürich"), starts(search = "ZURICH cafe"))
        assertEquals(listOf("Kaffee im Café Zürich"), starts(search = "café"))
        assertEquals(emptyList<String>(), starts(search = "cafe berlin"))
        assertEquals(listOf("100% of_it"), starts(search = "%"))
        assertEquals(2, starts(search = "  ").size)
    }

    @Test
    fun `each filter shows its kind`() = runBlocking {
        history.addText("words", null, now)
        history.addText(" https://example.com/a?b=c\n", null, now + 1)
        history.addText("see https://example.com", null, now + 2)
        history.addImage(picture(), now + 3)
        history.pin(all().last().id, true)
        assertEquals(listOf("see https://example.com", "words"), starts(Filter.TEXT))
        assertEquals(listOf(" https://example.com/a?b=c\n"), starts(Filter.LINKS))
        assertEquals(listOf(Kind.IMAGE), all(Filter.IMAGES).map { it.kind })
        assertEquals(listOf("words"), starts(Filter.PINNED))
        assertEquals(1, history.countPinned())
    }

    @Test
    fun `an image is kept as it was, with a small one beside it`() = runBlocking {
        val original = picture(width = 2000, height = 1000)
        history.addImage(original, now)
        history.addImage(original, now + 1)
        val image = all().single().image!!
        assertArrayEquals(original.readBytes(), image.file.readBytes())
        assertEquals(Triple("image/png", 2000, 1000), Triple(image.mime, image.width, image.height))
        assertTrue(image.thumbnail.length() in 1..<original.length())
        assertEquals(2, files.size)
    }

    @Test
    fun `what is no picture is refused`() {
        val broken = File.createTempFile("broken", null).apply { writeText("no picture") }
        assertThrows(IOException::class.java) { runBlocking { history.addImage(broken, now) } }
        assertEquals(emptyList<String>(), files)
    }

    @Test
    fun `deleting can be undone until it is forgotten`() = runBlocking {
        history.addImage(picture(), now)
        val clip = all().single()
        val id = clip.id
        history.delete(clip)
        assertEquals(now, history.removedUntil)
        assertEquals(0, all().size)
        history.restore(listOf(id))
        assertEquals(0, history.removedUntil)
        assertTrue(all().single().image!!.file.exists())
        history.delete(clip)
        history.forgetDeleted()
        history.restore(listOf(id))
        assertEquals(0, all().size)
        assertEquals(emptyList<String>(), files)
    }

    @Test
    fun `what was deleted stays so, also for a new process and after undoing another`() = runBlocking {
        history.addText("older", null, now - 5)
        history.addText("deleted", null, now)
        history.delete(all().first())
        history.forgetDeleted()
        history.delete(all().single())
        history.restore(listOf(1))
        assertEquals(now, history.removedUntil)
        assertEquals(now, newHistory().removedUntil)
    }

    @Test
    fun `undoing a deletion doesn't take back that all was cleared since`() = runBlocking {
        history.addText("deleted", null, now - 5)
        history.addText("cleared", null, now)
        val deleted = all().last()
        history.delete(deleted)
        history.clear(keepPinned = false)
        history.restore(listOf(deleted.id))
        assertEquals(now, history.removedUntil)
        history.delete(deleted)
        history.eraseAll()
        history.restore(listOf(deleted.id))
        assertEquals(now, history.removedUntil)
        assertEquals(0, all().size)
    }

    @Test
    fun `a new process finishes what the last one left`() = runBlocking {
        history.addText("deleted", null, now)
        history.addText("kept", null, now + 1)
        history.addImage(picture(), now + 2)
        history.delete(all().last())
        val stray = context.filesDir.resolve("clips/stray.png").apply { writeText("x") }
        history = newHistory()
        assertEquals(listOf("", "kept"), starts())
        assertFalse(stray.exists())
        assertEquals(2, files.size)
    }

    @Test
    fun `clips go after their time, but pinned ones stay`() = runBlocking {
        history.addText("pinned", null, now)
        history.addText("old", null, now)
        history.pin(all().first { it.start == "pinned" }.id, true)
        now += 24 * 29 * hour
        history.addText("new", null, now)
        assertEquals(3, all().size)
        now += 24 * 2 * hour
        history.expire()
        assertEquals(listOf("new", "pinned"), starts())
        keepFor = KeepFor.ALWAYS
        now += 24 * 9999 * hour
        history.expire()
        assertEquals(2, all().size)
    }

    @Test
    fun `clearing can spare the pinned ones`() = runBlocking {
        history.addText("a", null, now)
        history.addText("b", null, now + 1)
        history.addImage(picture(), now + 2)
        history.pin(all().last().id, true)
        history.clear(keepPinned = true)
        assertEquals(listOf("a"), starts())
        history.clear(keepPinned = false)
        assertEquals(0, all().size)
        assertEquals(emptyList<String>(), files)
    }

    @Test
    fun `nothing is left after erasing, and it goes on working`() = runBlocking {
        history.addText("a", null, now)
        history.addImage(picture(), now)
        history.eraseAll()
        assertEquals(emptyList<String>(), files)
        assertFalse(context.getDatabasePath("clips.db").exists())
        history.addText("b", null, now)
        assertEquals(listOf("b"), starts())
    }

    @Test
    fun `a clip learns which device it came from`() = runBlocking {
        history.addText("here", null, now)
        history.addText("there", null, now + 1, marker = "abc")
        assertEquals(listOf("", null), all().map { it.device })
        history.cameFrom("abc", "MacBook Air")
        assertEquals(listOf("MacBook Air", null), all().map { it.device })
        // Copied once more, this time on the phone.
        history.addText("there", null, now + 2)
        assertEquals(listOf(null, null), all().map { it.device })
    }

    @Test
    fun `a long text comes whole, and one too long doesn't come at all`() = runBlocking {
        val long = "語".repeat(ClipHistory.MAX_TEXT)
        history.addText(long, null, now)
        assertEquals(300, all().single().start.length)
        assertEquals(long, history.text(all().single().id)!!.text)
        history.addText(long + "語", null, now)
        history.addText(" \n ", null, now)
        assertEquals(1, all().size)
    }

    @Test
    fun `there is a limit, and pages stay quick below it`() = runBlocking {
        history.addText("first", null, now)
        history.pin(all().single().id, true)
        // All at once, as one by one takes ten seconds.
        SQLiteDatabase.openDatabase(context.getDatabasePath("clips.db"), OpenParams.Builder().build()).use {
            it.execSQL(
                """WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ${ClipHistory.MAX_CLIPS + 5})
                    INSERT INTO clips (hash, kind, copied_at, text, folded)
                    SELECT 'hash' || i, 'TEXT', $now + i, 'Clip number ' || i || hex(zeroblob(300)), 'clip number ' || i
                    FROM n"""
            )
        }
        history.expire()
        assertEquals(ClipHistory.MAX_CLIPS + 1, all().size)
        assertEquals("first", all().last().start)
        val begin = System.nanoTime()
        assertEquals(60, history.page(Filter.ALL, "", 0, 60).size)
        assertEquals(1, history.page(Filter.ALL, "number 4321", 0, 60).size)
        val ms = (System.nanoTime() - begin) / 1_000_000
        assertTrue("took $ms ms", ms < 500)
    }

    @Test
    fun `it stays closed until the first unlock`() = runBlocking {
        val user = shadowOf(context.getSystemService(UserManager::class.java))
        user.setUserUnlocked(false)
        history.addText("too early", null, now)
        history.addImage(picture(Color.RED), now)
        assertEquals(0, all().size)
        user.setUserUnlocked(true)
        history.addText("now", null, now)
        assertEquals(listOf("now"), starts())
    }

    @Test
    fun `a picture that is still being read doesn't come after erasing everything`() = runBlocking {
        val large = picture(Color.RED, 3000, 3000)
        val adding = launch(Dispatchers.IO) { history.addImage(large, now) }
        delay(20)
        history.eraseAll()
        adding.join()
        assertEquals(emptyList<String>(), starts())
        assertEquals(emptyList<String>(), files)
    }
}
