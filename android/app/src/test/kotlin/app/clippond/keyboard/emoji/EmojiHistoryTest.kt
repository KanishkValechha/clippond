package app.clippond.keyboard.emoji

import android.app.Application
import androidx.test.core.app.ApplicationProvider.getApplicationContext
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class EmojiHistoryTest {
    private var time = 1_800_000_000_000
    private val wave = Emoji(0, "👋", EmojiGroup.PEOPLE, "👋*")

    private fun history() = EmojiHistory(getApplicationContext<Application>()) { time }
        .also { runBlocking { it.load() } }

    private fun days(count: Int) {
        time += count * 24 * 3600 * 1000L
    }

    @Test
    fun `often used ones come first, but not forever`() {
        val history = history()
        repeat(5) { history.used("😂") }
        history.used("🍕")
        assertEquals(listOf("😂", "🍕"), history.recents)
        days(30)
        history.used("🍕")
        assertEquals(listOf("🍕", "😂"), history.recents)
    }

    @Test
    fun `of two used equally often, the later one comes first`() {
        val history = history()
        history.used("😂")
        days(1)
        history.used("🍕")
        assertEquals(listOf("🍕", "😂"), history.recents)
    }

    @Test
    fun `it is still there next time, until it is forgotten`() {
        history().apply { used("👋🏽"); chose(wave, "👋🏽") }
        val next = history()
        assertEquals(listOf("👋🏽"), next.recents)
        assertEquals("👋🏽", next.formOf(wave, skinTone = 1))
        next.forget()
        assertEquals(emptyList<String>(), history().recents)
        assertEquals("👋🏻", history().formOf(wave, skinTone = 1))
    }

    @Test
    fun `it doesn't grow without end`() {
        val history = history()
        for (i in 0 until 300) history.used(String(Character.toChars(0x1F300 + i)))
        assertEquals(64, history.recents.size)
    }

    @Test
    fun `it can be forgotten before it was loaded`() {
        history().used("👋")
        EmojiHistory(getApplicationContext<Application>()) { time }.forget()
        assertEquals(emptyList<String>(), history().recents)
    }
}
