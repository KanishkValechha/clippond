package app.clippond.keyboard.typing

import app.clippond.keyboard.words.Suggestions
import app.clippond.keyboard.words.Touch

/**
 * Looks words up without holding up the keys. Answers come on the main thread, and only the newest matters.
 * With `personal`, they include what was learned from the user.
 */
interface Words {
    fun suggest(touches: List<Touch>, before: List<String>, personal: Boolean, onAnswer: (Suggestions) -> Unit)
    /** The same, but waits for it. For a space right after a letter. */
    fun suggestNow(touches: List<Touch>, before: List<String>, personal: Boolean): Suggestions
    fun next(before: List<String>, personal: Boolean, onAnswer: (List<String>) -> Unit)
    /** `path` holds x and y in turn, in letter widths and rows. */
    fun swipe(path: FloatArray, before: List<String>, personal: Boolean, onAnswer: (List<String>) -> Unit)
    /** `sure` if the user insisted on this word. */
    fun learn(word: String, before: List<String>, sure: Boolean = false)
    fun forget(word: String)
}
