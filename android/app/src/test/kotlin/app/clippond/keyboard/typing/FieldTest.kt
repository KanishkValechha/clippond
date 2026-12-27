package app.clippond.keyboard.typing

import android.text.InputType
import android.view.inputmethod.EditorInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class FieldTest {
    private fun field(type: Int) = Field.of(EditorInfo().apply { inputType = type })

    @Test
    fun `a name begins with a capital, also if the app forgets to say that it is text`() {
        val name = InputType.TYPE_TEXT_VARIATION_PERSON_NAME or InputType.TYPE_TEXT_FLAG_CAP_WORDS
        for (type in listOf(name, name or InputType.TYPE_CLASS_TEXT)) {
            val field = field(type)
            assertEquals(InputType.TYPE_TEXT_FLAG_CAP_WORDS, field.capitals)
            assertTrue(field.suggests)
            assertFalse(field.corrects)
        }
        assertEquals(0, field(InputType.TYPE_NULL).capitals)
    }

    @Test
    fun `every kind of password is one`() {
        val text = InputType.TYPE_CLASS_TEXT
        for (type in listOf(
            text or InputType.TYPE_TEXT_VARIATION_PASSWORD,
            text or InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD,
            text or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD,
            InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_VARIATION_PASSWORD,
        )) {
            val field = field(type)
            assertTrue(field.isPassword && field.private)
            assertFalse(field.suggests || field.corrects || field.learns)
        }
    }
}
