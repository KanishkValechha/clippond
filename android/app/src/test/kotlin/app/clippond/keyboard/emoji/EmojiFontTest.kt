package app.clippond.keyboard.emoji

import android.app.Application
import androidx.test.core.app.ApplicationProvider.getApplicationContext
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class EmojiFontTest {
    private val context = getApplicationContext<Application>()
    private val list = EmojiList.parse(listOf("🫨 🫩", "=SMILEYS", "😀", "🫨", "🫩", "=PEOPLE", "👋\t👋*"))
    private val asked = mutableListOf<String>()

    private fun drawable(vararg missing: String): List<String> {
        asked.clear()
        return EmojiFont(context) { asked += it; it !in missing }.drawable(list).map(Emoji::text)
    }

    @Test
    fun `the answer is kept`() {
        assertEquals(listOf("😀", "🫨", "👋"), drawable("🫩"))
        assertTrue("😀" in asked)
        assertEquals(listOf("😀", "🫨", "👋"), drawable("🫩"))
        assertEquals("only the newest are checked", listOf("🫨", "🫩"), asked)
    }

    @Test
    fun `a new font is noticed`() {
        drawable("🫩")
        assertEquals(listOf("😀", "🫨", "🫩", "👋"), drawable())
    }
}
