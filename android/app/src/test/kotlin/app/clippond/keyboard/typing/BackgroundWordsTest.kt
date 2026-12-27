package app.clippond.keyboard.typing

import android.os.Looper
import app.clippond.keyboard.words.TestLists
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

@RunWith(RobolectricTestRunner::class)
class BackgroundWordsTest {
    /** Stands for whatever may be wrong with a list. */
    private object Broken : AbstractList<String>() {
        override val size get() = 1
        override fun get(index: Int): String = throw IndexOutOfBoundsException()
    }

    @Test
    fun `there is always an answer, and a mistake ends nothing`() {
        val words = BackgroundWords { null }
        val answers = mutableListOf<List<String>>()
        fun until(count: Int) = repeat(500) {
            shadowOf(Looper.getMainLooper()).idle()
            if (answers.size < count) Thread.sleep(10)
        }
        // Before the lists are open.
        words.swipe(FloatArray(4), emptyList(), personal = true) { answers += it }
        words.open { TestLists.engine("en") }
        words.next(Broken, personal = true) { answers += it }
        words.next(listOf("thank"), personal = true) { answers += it.take(1) }
        until(3)
        assertEquals(listOf(emptyList(), emptyList(), listOf("you")), answers)
        words.close()
    }
}
