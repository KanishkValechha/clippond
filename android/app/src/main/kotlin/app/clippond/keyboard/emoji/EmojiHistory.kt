package app.clippond.keyboard.emoji

import android.content.Context
import android.content.SharedPreferences
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.edit
import app.clippond.keyboard.clips.isUnlocked
import kotlin.math.log2
import kotlin.math.pow
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Which emoji were used, and in which skin tone, kept on this phone only. Don't pass
 * it to anything that is shown in a private field. Use it on the main thread.
 */
@Stable
class EmojiHistory(private val context: Context, private val now: () -> Long = System::currentTimeMillis) {
    private var prefs by mutableStateOf<SharedPreferences?>(null)
    val isLoaded get() = prefs != null

    /** For each emoji how much it is worth, see [used]. */
    private var worth by mutableStateOf(emptyMap<String, Double>())

    /** The form of each emoji that was picked last. */
    internal var tones by mutableStateOf(emptyMap<String, String>())
        private set

    /** The most used and latest ones first. */
    val recents: List<String> get() = worth.entries.sortedByDescending { it.value }.map { it.key }

    /** What was read before that must not come back. */
    private var timesForgotten = 0

    /** Does nothing before the phone is first unlocked. Call it again whenever the panel opens. */
    suspend fun load() {
        if (prefs != null || !context.isUnlocked()) return
        val before = timesForgotten
        val (opened, saved) = withContext(Dispatchers.IO) {
            val opened = open()
            opened to listOf(RECENTS, TONES).map { opened.getString(it, null).orEmpty() }
        }
        prefs = opened
        if (timesForgotten != before) return
        worth = saved[0].pairs().mapNotNull { (emoji, worth) -> worth.toDoubleOrNull()?.let { emoji to it } }.toMap()
        tones = saved[1].pairs().toMap()
    }

    /**
     * Every use counts as one, and as half of that some days later. The logarithm of
     * the sum, counted from a fixed day, stays right without ever being touched again.
     */
    fun used(text: String) {
        val today = now() / HALVED_AFTER
        val before = worth[text]?.let { 2.0.pow(it - today) } ?: 0.0
        val more = worth + (text to today + log2(before + 1))
        worth = more.entries.sortedByDescending { it.value }.take(MOST).associate { it.key to it.value }
        prefs?.edit { putString(RECENTS, worth.asLines()) }
    }

    /** The one the user picked last, or else the one from the settings. */
    fun formOf(emoji: Emoji, skinTone: Int): String =
        tones[emoji.text]?.takeIf { emoji.one != null } ?: emoji.inTone(skinTone)

    fun chose(emoji: Emoji, form: String) {
        tones = tones + (emoji.text to form)
        prefs?.edit { putString(TONES, tones.asLines()) }
    }

    /** Also what was not loaded yet. */
    fun forget() {
        timesForgotten++
        worth = emptyMap()
        tones = emptyMap()
        open().edit(commit = true) { clear() }
    }

    private fun open() = context.getSharedPreferences("emoji", Context.MODE_PRIVATE)

    private fun Map<String, Any>.asLines() = entries.joinToString("\n") { "${it.key}\t${it.value}" }

    private fun String.pairs() = lines().filter { '\t' in it }.map { it.substringBefore('\t') to it.substringAfter('\t') }

    private companion object {
        const val RECENTS = "recents"
        const val TONES = "tones"
        const val HALVED_AFTER = 3 * 24 * 3600 * 1000.0
        const val MOST = 64
    }
}
