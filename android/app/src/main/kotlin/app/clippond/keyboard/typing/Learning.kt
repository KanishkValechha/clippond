package app.clippond.keyboard.typing

/**
 * Passes on which words may be learned. A field can hold text from before, from private
 * mode or from somebody else, so only what was typed here while learning was allowed
 * counts, and that goes for the words before a word too.
 */
internal class Learning(private val words: Words, private val allowed: () -> Boolean) {
    private val typedHere = HashSet<String>()

    val isAllowed get() = allowed()

    /** Another field, or other rules. */
    fun start() = typedHere.clear()

    fun knows(word: String) = word.lowercase() in typedHere

    fun learn(text: String, before: List<String>, sure: Boolean = false) {
        if (!allowed()) return
        words.learn(text, before.takeLastWhile(::knows), sure)
        text.split(' ').forEach { typedHere += it.lowercase() }
    }
}
