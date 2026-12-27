package app.clippond.keyboard.typing

import android.os.Handler
import android.os.Looper
import android.util.Log
import app.clippond.keyboard.words.LearnedWords
import app.clippond.keyboard.words.LetterMap
import app.clippond.keyboard.words.Suggestions
import app.clippond.keyboard.words.Touch
import app.clippond.keyboard.words.WordEngine
import java.util.concurrent.Callable
import java.util.concurrent.ExecutionException
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException

/**
 * Runs the word engine on a thread of its own, where it opens its files as well.
 * `learned` is null before the phone is first unlocked.
 */
class BackgroundWords(private val learned: () -> LearnedWords?) : Words {
    private val thread = Executors.newSingleThreadExecutor { Thread(it, "words") }
    private val main = Handler(Looper.getMainLooper())

    /** Counts the letters looked up, as nobody waits for an answer once the next one is typed. */
    @Volatile private var asked = 0
    /** Set once it is open, as reading it would hold up the keys. */
    @Volatile private var memory: LearnedWords? = null

    // Only for that thread
    private var engine: WordEngine? = null
    private var letters: LetterMap? = null

    fun open(make: () -> WordEngine) {
        thread.execute {
            engine = make().also { new -> letters?.let { new.letters = it } }
            memory = learned()
        }
        // The first lookups are slow, and a space doesn't wait that long for a correction.
        for (length in 1..PRACTICE.length) ask(NOTHING, { find(PRACTICE.take(length).map { Touch(it.code) }, emptyList(), true) }) {}
    }

    fun use(map: LetterMap) = thread.execute {
        letters = map
        engine?.letters = map
    }

    override fun suggest(touches: List<Touch>, before: List<String>, personal: Boolean, onAnswer: (Suggestions) -> Unit) {
        asked++
        val mine = asked
        ask(NOTHING, { if (mine == asked) find(touches, before, personal) else NOTHING }, onAnswer)
    }

    override fun suggestNow(touches: List<Touch>, before: List<String>, personal: Boolean): Suggestions = try {
        asked++
        thread.submit(Callable { find(touches, before, personal) }).get(LONGEST_WAIT_MS, TimeUnit.MILLISECONDS)
    } catch (_: TimeoutException) {
        NOTHING
    } catch (_: ExecutionException) {
        NOTHING
    }

    override fun next(before: List<String>, personal: Boolean, onAnswer: (List<String>) -> Unit) =
        ask(emptyList(), { engine?.next(before, personal).orEmpty() }, onAnswer)

    override fun swipe(path: FloatArray, before: List<String>, personal: Boolean, onAnswer: (List<String>) -> Unit) =
        ask(emptyList(), { engine?.swipe(path, before, personal).orEmpty() }, onAnswer)

    override fun learn(word: String, before: List<String>, sure: Boolean) {
        val memory = memory ?: return
        val erased = memory.timesErased
        ask(Unit, { memory.learn(word, before, sure, erased) }) {}
    }

    override fun forget(word: String) {
        val memory = memory ?: return
        val erased = memory.timesErased
        ask(Unit, { memory.forget(word, erased) }) {}
    }

    fun close() = thread.shutdown()

    private fun find(touches: List<Touch>, before: List<String>, personal: Boolean) =
        engine?.suggest(touches, before, personal) ?: NOTHING

    /** Always answers, as what is typed after a swipe waits for that. */
    private fun <T> ask(otherwise: T, what: () -> T, onAnswer: (T) -> Unit) = thread.execute {
        val answer = try {
            what()
        } catch (e: RuntimeException) {
            // Somebody can still type without suggestions, but not without a keyboard.
            Log.w("Clippond", "no words: ${e.javaClass.simpleName}")
            otherwise
        }
        main.post { onAnswer(answer) }
    }

    private companion object {
        val NOTHING = Suggestions(emptyList(), null)
        /** A space is worth waiting for a correction, but not for long. */
        const val LONGEST_WAIT_MS = 60L
        /** Any mistake will do. */
        const val PRACTICE = "recieve"
    }
}
