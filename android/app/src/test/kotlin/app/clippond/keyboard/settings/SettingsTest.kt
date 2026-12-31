package app.clippond.keyboard.settings

import app.clippond.keyboard.look.DUSK
import app.clippond.keyboard.look.MOSS
import app.clippond.keyboard.look.PAPER
import app.clippond.keyboard.themes.save
import app.clippond.keyboard.themes.withNewTheme
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

@RunWith(RobolectricTestRunner::class)
class SettingsTest {
    private val resources = RuntimeEnvironment.getApplication().resources
    private val all = allSettings.values.flatten().flatMap { it.settings.asList() }

    private fun found(query: String) = search(query, resources::getString)
        .values.flatten().map { resources.getString(it.name) }

    @Test
    fun `finds by name, by what others call it, and whatever the case and accents`() {
        assertEquals(listOf("Vibrate"), found("HAPTIC"))
        assertEquals(listOf("Theme"), found("material yóu"))
        assertTrue("Swipe to type" in found("glide"))
        assertTrue("Height" in found("look height"))
        assertEquals(listOf("Hold space"), found("switch keyboard"))
        assertEquals(emptyList<String>(), found("  "))
        assertEquals(emptyList<String>(), found("nothing like this"))
    }

    @Test
    fun `every page on the main page has settings`() {
        assertEquals(KeyboardPage.entries.filter { it.icon != null }.toSet(), allSettings.keys)
    }

    @Test
    fun `every switch changes its own setting and nothing else`() {
        val before = KeyboardSettings()
        for (toggle in all.filterIsInstance<Toggle>()) {
            val was = toggle.get(before)
            val after = toggle.set(before, !was)
            assertEquals(resources.getString(toggle.name), !was, toggle.get(after))
            assertEquals(before, toggle.set(after, was))
        }
    }

    @Test
    fun `turning the history on doesn't make the keyboard anew`() {
        val off = KeyboardSettings(keepClips = false)
        assertEquals(off.forView(), off.copy(keepClips = true).forView())
        // What shows on the keyboard still makes it anew.
        assertNotEquals(off.forView(), off.copy(numberRow = true).forView())
        assertNotEquals(off.forView(), off.copy(private = true).forView())
    }

    /** It may be the keyboard with which the name is typed. */
    @Test
    fun `naming a theme doesn't make the keyboard anew, and other themes don't either`() {
        val before = KeyboardSettings().withNewTheme("One", DUSK).withNewTheme("Two", MOSS)
        val (one, two) = before.ownThemes
        assertEquals(before.forView(), before.save(two.copy(name = "Three")).forView())
        assertEquals(before.forView(), before.save(one.copy(colors = PAPER)).forView())
        assertNotEquals(before.forView(), before.save(two.copy(colors = PAPER)).forView())
    }

    @Test
    fun `every slider reaches its default and both ends`() {
        val now = KeyboardSettings()
        for (slide in all.filterIsInstance<Slide>()) {
            val name = resources.getString(slide.name)
            val steps = slide.range step slide.step
            assertTrue(name, slide.get(now) in steps)
            assertEquals(name, slide.range.last, steps.last)
            // Steps are counted from zero.
            assertEquals(name, 0, slide.range.first % slide.step)
            assertEquals(name, slide.range.last, slide.get(slide.set(now, slide.range.last)))
        }
    }

    @Test
    fun `moves within the list only`() {
        val list = listOf("a", "b", "c")
        assertEquals(listOf("b", "a", "c"), list.moved("a", 1))
        assertEquals(listOf("c", "a", "b"), list.moved("c", -2))
        assertEquals(list, list.moved("c", 1))
        assertEquals(list, list.moved("gone", 1))
    }
}
