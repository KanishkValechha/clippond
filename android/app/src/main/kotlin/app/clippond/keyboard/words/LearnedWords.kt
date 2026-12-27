package app.clippond.keyboard.words

import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * The words somebody uses, which only this phone knows. They make suggestions personal, and a word that no list has is
 * known from the second time on. Any thread may call this. Reading the file happens in the constructor, writing it in
 * the background, a moment after a change.
 */
class LearnedWords(private val file: File) {
    internal class Entry(val word: String, val keys: ByteArray, var count: Int, var used: Int, val own: Boolean) {
        val isKnown get() = count >= 2
    }

    /** How a list writes a word, "the" for "The", or null if none has it. Set by [WordEngine]. */
    @Volatile
    internal var listed: (String) -> String? = { null }

    private val words = HashMap<String, Entry>()
    private val pairs = HashMap<String, HashMap<String, Int>>()
    private val blocked = HashSet<String>()
    /** Whoever learns a word later than it was typed passes on what this was then. */
    @Volatile
    var timesErased = 0
        private set
    private var clock = 0
    private var total = 0

    /** All entries, replaced whenever one comes or goes, so that a search needs no lock. */
    @Volatile
    internal var entries = emptyArray<Entry>()
        private set

    init {
        load()
    }

    /** Remembers that `word` was written after `before`. `sure` if somebody insisted on it, so that once is enough. */
    @Synchronized
    fun learn(word: String, before: List<String>, sure: Boolean = false, erased: Int = timesErased) {
        if (erased != timesErased) return
        val known = listed(word.replace('’', '\''))
        val text = known ?: word.replace('’', '\'')
        val keys = keysOf(text)
        if (keys == null || keys.isEmpty() || keys.length > LONGEST) return
        if (sure) blocked.remove(text.lowercase()) else if (text.lowercase() in blocked) return
        val entry = words[text]
        if (entry == null) {
            if (words.size >= MOST_WORDS) dropOldest()
            words[text] = Entry(text, ByteArray(keys.length) { (keys[it] - 'a').toByte() }, if (sure) 2 else 1, ++clock, known == null)
            entries = words.values.toTypedArray()
        } else {
            entry.count = maxOf(entry.count + 1, if (sure) 2 else 1)
            entry.used = ++clock
        }
        total++
        before.lastOrNull()?.let { previous ->
            if (pairs.size < MOST_WORDS || previous.lowercase() in pairs) {
                val after = pairs.getOrPut(previous.lowercase()) { HashMap() }
                if (after.size < MOST_FOLLOWERS || text in after) after.merge(text, 1, Int::plus)
            }
        }
        saveSoon()
    }

    /** Forgets `word` and never suggests it again, whatever list it is in. */
    @Synchronized
    fun forget(word: String, erased: Int = timesErased) {
        if (erased != timesErased) return
        val text = word.replace('’', '\'').lowercase()
        blocked.add(text)
        words.keys.removeAll { it.lowercase() == text }
        entries = words.values.toTypedArray()
        pairs.remove(text)
        pairs.values.forEach { after -> after.keys.removeAll { it.lowercase() == text } }
        saveSoon()
    }

    /** The words that no list has and that are known by now, from A to Z. */
    @Synchronized
    fun all(): List<String> = words.values.filter { it.own && it.isKnown }.map { it.word }.sortedBy { it.lowercase() }

    /** When this returns, nothing is left in the file either. */
    fun eraseAll() {
        synchronized(this) {
            timesErased++
            words.clear()
            pairs.clear()
            blocked.clear()
            total = 0
            entries = emptyArray()
        }
        synchronized(files) {
            file.delete()
            new.delete()
        }
        // If it can't be deleted, it is at least emptied.
        if (file.exists()) saveSoon()
    }

    @Synchronized
    internal fun knows(word: String): Boolean = words[word]?.isKnown == true

    @Synchronized
    internal fun isBlocked(word: String): Boolean = blocked.isNotEmpty() && word.lowercase() in blocked

    /** The words that came after `previous`, and how often. */
    @Synchronized
    internal fun after(previous: String): Map<String, Int> = pairs[previous.lowercase()]?.toMap().orEmpty()

    internal val size: Int
        @Synchronized get() = total

    private fun dropOldest() {
        // A tenth at once, so that it doesn't happen at every new word.
        val old = words.values.sortedBy { it.used + 50 * it.count }.take(MOST_WORDS / 10)
        old.forEach { words.remove(it.word) }
        val gone = old.mapTo(HashSet()) { it.word }
        pairs.values.forEach { it.keys.removeAll(gone) }
        pairs.keys.removeAll { it in gone || pairs[it]?.isEmpty() == true }
    }

    private fun load() {
        val lines = try {
            file.readLines()
        } catch (_: IOException) {
            return
        }
        for (line in lines) {
            val fields = line.split('\t')
            val count = fields.getOrNull(1)?.toIntOrNull() ?: continue
            val word = fields.getOrNull(2) ?: continue
            when (fields[0]) {
                "word", "own" -> keysOf(word)?.takeIf { it.length in 1..LONGEST }?.let { keys ->
                    words[word] = Entry(word, ByteArray(keys.length) { (keys[it] - 'a').toByte() }, count, ++clock, fields[0] == "own")
                    total += count
                }
                "pair" -> fields.getOrNull(3)?.let { pairs.getOrPut(word) { HashMap() }[it] = count }
                "never" -> blocked.add(word)
            }
        }
        entries = words.values.toTypedArray()
    }

    @Synchronized
    private fun content(): String = buildString {
        for (entry in words.values.sortedBy { it.used }) append("${if (entry.own) "own" else "word"}\t${entry.count}\t${entry.word}\n")
        for ((previous, after) in pairs) for ((word, count) in after) append("pair\t$count\t$previous\t$word\n")
        for (word in blocked) append("never\t0\t$word\n")
    }

    private val waiting = AtomicBoolean()
    private val new = File(file.path + ".new")
    /** Held while they are written or deleted. */
    private val files = Any()

    private fun saveSoon() {
        if (waiting.compareAndSet(false, true)) writer.schedule(::save, SAVE_AFTER_MS, TimeUnit.MILLISECONDS)
    }

    /** Writes a new file beside the old one and then puts it in its place, so that there is always a whole one. */
    private fun save() = synchronized(files) {
        waiting.set(false)
        try {
            file.absoluteFile.parentFile?.mkdirs()
            FileOutputStream(new).use {
                it.write(content().toByteArray())
                it.fd.sync()
            }
            Files.move(new.toPath(), file.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE)
        } catch (_: IOException) {
            new.delete()
        }
    }

    /** Waits until everything so far is in the file. */
    internal fun flush() {
        writer.submit(::save).get()
    }

    private companion object {
        const val MOST_WORDS = 5000
        const val MOST_FOLLOWERS = 60
        const val SAVE_AFTER_MS = 1500L
        val writer = Executors.newSingleThreadScheduledExecutor { task ->
            Thread(task, "learned-words").apply { isDaemon = true }
        }
    }
}
