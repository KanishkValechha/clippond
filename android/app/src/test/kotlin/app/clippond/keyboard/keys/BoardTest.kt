package app.clippond.keyboard.keys

import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.settings.Shape
import app.clippond.keyboard.typing.Field
import app.clippond.keyboard.typing.FieldKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class BoardTest {
    private val everyField = FieldKind.entries.map { Field(kind = it) }

    private fun boards(settings: KeyboardSettings, language: Language, field: Field = Field()) =
        Boards(settings.copy(languages = listOf(language, Language.ENGLISH).distinct()), language, field, "€")

    @Test
    fun `every board fits and has no key that is too small`() {
        for (language in Language.entries) for (field in everyField) for (shape in listOf(Shape.FULL, Shape.SPLIT)) {
            for (page in Page.entries) for (numbers in listOf(true, false)) {
                val rows = boards(KeyboardSettings(numberRow = numbers), language, field).rows(page)
                val board = Board.place(rows, 1000f, 400f, shape)
                val what = "$language $field $shape $page"
                for (key in board.keys) {
                    assertTrue("$what: $key", key.left >= -0.1f && key.right <= 1000.1f && key.bottom <= 400.1f)
                    assertTrue("$what: $key", key.right - key.left > if (shape == Shape.SPLIT) 45 else 60)
                }
                for (row in board.keys.groupBy { it.top }.values) {
                    row.zipWithNext { a, b -> assertTrue("$what: $a and $b", b.left >= a.right - 0.1f) }
                }
            }
        }
    }

    @Test
    fun `each board can be left and has what everybody needs`() {
        for (page in Page.entries) {
            val does = boards(KeyboardSettings(), Language.ENGLISH).rows(page).flatMap { it.keys }.map { it.does }
            assertTrue("$page", Does.Delete in does && Does.Enter in does && Does.Space in does)
            if (page != Page.PHONE) assertTrue("$page", does.any { it is Does.Show })
        }
    }

    @Test
    fun `a PIN has nothing but digits to type`() {
        val pin = boards(KeyboardSettings(), Language.ENGLISH, Field(FieldKind.NUMBER, isPin = true))
        val typed = pin.rows(Page.NUMBERS).flatMap { it.keys }.flatMap { listOf(it.label) + it.more }
        assertEquals("0123456789", typed.sorted().joinToString(""))
        val left = pin.rows(Page.EDIT).flatMap { it.keys }.map { it.does }.filterIsInstance<Does.Show>()
        assertEquals(listOf(Does.Show(Page.NUMBERS)), left)
    }

    @Test
    fun `every letter of an alphabet is there, or behind another one`() {
        val alphabets = mapOf(
            Language.GERMAN to "abcdefghijklmnopqrstuvwxyzäöüß",
            Language.FRENCH to "abcdefghijklmnopqrstuvwxyzàâæçéèêëîïôœùûüÿ",
            Language.POLISH to "abcdefghijklmnopqrstuvwxyząćęłńóśźż",
            Language.TURKISH to "abcçdefgğhıijklmnoöprsştuüvyz",
            Language.CZECH to "aábcčdďeéěfghiíjklmnňoópqrřsštťuúůvwxyýzž",
            Language.RUSSIAN to "абвгдеёжзийклмнопрстуфхцчшщъыьэюя",
            Language.UKRAINIAN to "абвгґдеєжзиіїйклмнопрстуфхцчшщьюя",
            Language.GREEK to "αάβγδεέζηήθιίϊΐκλμνξοόπρσςτυύϋΰφχψωώ",
        )
        for ((language, letters) in alphabets) {
            val keys = boards(KeyboardSettings(), language).rows(Page.LETTERS).flatMap { it.keys }
            val typed = keys.flatMap { listOf(it.label) + it.more }.toSet()
            assertEquals("$language", emptyList<String>(), letters.map(Char::toString) - typed)
        }
    }

    @Test
    fun `an address has its signs at hand`() {
        fun bottom(kind: FieldKind) =
            boards(KeyboardSettings(), Language.ENGLISH, Field(kind)).rows(Page.LETTERS).last().keys.map { it.label }
        assertTrue("@" in bottom(FieldKind.EMAIL))
        assertTrue("/" in bottom(FieldKind.WEB))
        assertTrue("," in bottom(FieldKind.TEXT))
    }

    @Test
    fun `the word engine gets the letters in widths and rows`() {
        val board = Board.place(boards(KeyboardSettings(numberRow = true), Language.ENGLISH).rows(Page.LETTERS), 1000f, 480f)
        val letters = board.letters
        val q = letters.letters.indexOf('q'.code)
        val a = letters.letters.indexOf('a'.code)
        assertEquals(26, letters.letters.size)
        assertEquals(0.5f, letters.x[q], 0.01f)
        assertEquals(0.5f, letters.y[q], 0.01f)
        assertEquals(1f, letters.x[a], 0.01f)
        assertEquals(1.5f, letters.y[a], 0.01f)
    }

    @Test
    fun `the choices of a long press stay on the screen`() {
        val board = Board.place(boards(KeyboardSettings(), Language.ENGLISH).rows(Page.LETTERS), 1000f, 400f)
        for (key in board.keys.filter { it.key.more.isNotEmpty() }) {
            val choices = Choices(key.key.more, key, 110f, 120f, 1000f, highest = -80f)
            assertTrue("$key", choices.left >= 0 && choices.left + choices.width <= 1000.1f)
            // The finger is still on the key, and has the most likely one.
            choices.moveTo(key.centerX, key.centerY)
            assertEquals("$key", 0, choices.chosen)
        }
    }
}
