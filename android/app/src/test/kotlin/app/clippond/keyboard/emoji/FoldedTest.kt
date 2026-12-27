package app.clippond.keyboard.emoji

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FoldedTest {
    @Test
    fun `accents and case are gone`() {
        assertEquals("ecole strasse oeuf lodz", fold("École Straße Œuf Łódź"))
        assertEquals(listOf("face", "with", "x", "eyes"), wordsOf(fold("Face with X-eyes")))
    }

    @Test
    fun `one mistake is forgiven`() {
        for (typed in listOf("elephant", "elehpant", "elepant", "eleephant", "elaphant", "eleph", "xlephant")) {
            assertTrue(typed, startsNearly("elephant", typed))
        }
        for (typed in listOf("elpehnat", "elephants of", "tiger")) assertFalse(typed, startsNearly("elephant", typed))
    }
}
