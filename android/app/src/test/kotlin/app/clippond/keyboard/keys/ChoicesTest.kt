package app.clippond.keyboard.keys

import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.typing.Field
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Keys of 100 by 100 pixels, with a bar of 80 above them. */
class ChoicesTest {
    private val settings = KeyboardSettings(languages = listOf(Language.ENGLISH, Language.GERMAN))
    private val board = Board.place(Boards(settings, Language.ENGLISH, Field(), "$").rows(Page.LETTERS), 1000f, 400f)

    @Test
    fun `a finger gets the choice that it is on, however many there are`() {
        for (key in listOf(board.at(50f, 50f), board.at(950f, 50f), board.at(300f, 350f))) {
            for (count in 1..19) {
                val choices = Choices(List(count) { "$it" }, key, 400f, 120f, 1000f, highest = -80f)
                assertTrue(choices.top >= -80f && choices.top + choices.height <= key.bottom)
                for (i in choices.texts.indices) {
                    choices.moveTo(
                        choices.left + (choices.columnOf(i) + 0.5f) * choices.cellWidth,
                        choices.top + choices.height - (choices.rowOf(i) + 0.5f) * choices.cellHeight,
                    )
                    assertEquals("$i of $count", i, choices.chosen)
                }
            }
        }
    }
}
