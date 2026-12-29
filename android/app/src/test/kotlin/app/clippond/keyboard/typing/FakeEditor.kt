package app.clippond.keyboard.typing

import app.clippond.keyboard.words.Suggestions
import app.clippond.keyboard.words.Touch

/** A text field as it should behave. `|` is the cursor and `[]` the word that is being typed. */
class FakeEditor(private val field: () -> Field = { Field() }) : Editor {
    val text = StringBuilder()
    var start = 0
    var end = 0
    private var word: IntRange? = null
    val pressed = mutableListOf<Int>()
    val keyed = StringBuilder()
    var actions = 0

    override fun toString() = buildString {
        for (i in 0..text.length) {
            if (word?.first == i) append('[')
            if (word?.let { it.last + 1 } == i) append(']')
            if (i == start) append('|')
            if (i == end && end != start) append('|')
            if (i < text.length) append(text[i])
        }
    }

    override fun beforeOrNull(length: Int) = text.substring((start - length).coerceAtLeast(0), start)
    override fun after(length: Int) = text.substring(end, (end + length).coerceAtMost(text.length))
    override val hasSelection get() = start != end
    override val knowsCursor = true
    override val isAtStart get() = end == 0

    private fun replace(new: String): Int {
        val from = word?.first ?: start
        val to = word?.let { it.last + 1 } ?: end
        text.replace(from, to, new)
        start = from + new.length
        end = start
        return from
    }

    override fun compose(text: String): Boolean {
        val from = replace(text)
        word = if (text.isEmpty()) null else from until from + text.length
        return true
    }

    override fun commit(text: String) {
        replace(text)
        word = null
    }

    override fun finishComposing() {
        word = null
    }

    override fun composeBefore(word: String): Boolean {
        this.word = start - word.length until start
        return true
    }

    override fun deleteBefore(length: Int) {
        check(word == null) { "Android leaves out the word that is being typed" }
        text.delete(start - length, start)
        start -= length
        end = start
    }

    override fun selectBefore(length: Int) {
        start = end - length
    }

    override fun canMove(steps: Int) = (start + steps).coerceIn(0, text.length) != start

    override fun moveCursor(steps: Int): Boolean {
        if (!canMove(steps)) return false
        val to = (start + steps).coerceIn(0, text.length)
        start = to
        end = to
        return true
    }

    override fun press(keyCode: Int) {
        pressed += keyCode
    }

    override fun pressFor(text: String) {
        keyed.append(text)
    }

    override fun enterAction() {
        actions++
    }

    override fun wantsCapital(): Boolean {
        val left = text.substring(0, start).trimEnd(' ')
        return field().capitals != 0 && (left.isEmpty() || left.last() in ".!?\n") && (start == 0 || text[start - 1] in " \n")
    }

    override fun together(what: () -> Unit) = what()
}

/** Knows a few corrections, and answers at once or when told to. */
class FakeWords : Words {
    val corrections = mutableMapOf("teh" to "the", "helo" to "hello", "dont" to "don't", "Teh" to "The")
    val learned = mutableListOf<String>()
    val sure = mutableListOf<String>()
    val forgotten = mutableListOf<String>()
    var drawn = listOf("hello", "hollow")
    var later: MutableList<() -> Unit>? = null
    var asked = emptyList<String>()
    /** Whether the last question was also for what was learned. */
    var personal = false
    /** Each learned word after the word that it was learned to follow. */
    val pairs = mutableListOf<String>()

    private fun answer(what: () -> Unit) {
        later?.add(what) ?: what()
    }

    private fun find(touches: List<Touch>): Suggestions {
        val word = buildString { touches.forEach { appendCodePoint(it.letter) } }
        val right = corrections[word]
        return Suggestions(listOfNotNull(right, word + "s"), right)
    }

    override fun suggest(touches: List<Touch>, before: List<String>, personal: Boolean, onAnswer: (Suggestions) -> Unit) {
        asked = before
        this.personal = personal
        answer { onAnswer(find(touches)) }
    }

    override fun suggestNow(touches: List<Touch>, before: List<String>, personal: Boolean) = find(touches)
    override fun next(before: List<String>, personal: Boolean, onAnswer: (List<String>) -> Unit) = answer { onAnswer(listOf("next")) }
    override fun swipe(path: FloatArray, before: List<String>, personal: Boolean, onAnswer: (List<String>) -> Unit) = answer { onAnswer(drawn) }
    override fun learn(word: String, before: List<String>, sure: Boolean) {
        learned += word
        before.lastOrNull()?.let { pairs += "$it $word" }
        if (sure) this.sure += word
    }
    override fun forget(word: String) {
        forgotten += word
    }
}
