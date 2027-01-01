package app.clippond.keyboard.emoji

import androidx.compose.runtime.Immutable
import app.clippond.keyboard.keys.Language
import java.util.TreeMap

/** Everything known about the emoji this phone can draw. It never changes, so any thread may read it. */
@Immutable
class EmojiBook internal constructor(
    val emoji: List<Emoji>,
    /** Words that surely mean an emoji, for the suggestions above the keys. */
    internal val words: Map<Language, TreeMap<String, List<String>>> = emptyMap(),
    internal val names: Map<Language, EmojiNames> = emptyMap(),
) {
    val groups: Map<EmojiGroup, List<Emoji>> = emoji.groupBy(Emoji::group)

    private val byText = HashMap<String, Emoji>(emoji.size * 2).apply {
        for (one in emoji) {
            one.two?.let { put(Emoji.bare(it.replace("*", "")), one) }
        }
        for (one in emoji) put(Emoji.bare(one.text), one)
    }

    /** The emoji that `text` is a form of. */
    fun find(text: String): Emoji? = byText[Emoji.bare(text)]

    /** What TalkBack says. */
    fun name(text: String, language: Language): String {
        val names = names[language] ?: names[Language.ENGLISH] ?: return text
        val emoji = find(text) ?: return text
        val tones = Emoji.TONES.indices.filter { Emoji.TONES[it] in text }.sortedBy { text.indexOf(Emoji.TONES[it]) }
        return (listOf(names.name(emoji.index)) + tones.map { names.toneName(it + 1) }).joinToString()
    }

    /** The best emoji for one typed word, or none if it isn't clear. */
    fun forWord(word: String, languages: List<Language>): List<Emoji> {
        val typed = word.lowercase()
        val meanings = languages.mapNotNull { words[it]?.meaning(typed, it) }
        // An empty one is of a word that means something else there, such as "sun" in Hinglish.
        return if (meanings.any { it.isEmpty() }) emptyList() else meanings.firstOrNull().orEmpty().mapNotNull(::find)
    }

    private fun Map<String, List<String>>.meaning(word: String, language: Language): List<String>? =
        get(word) ?: if (language in S_FOR_MANY && word.length > 4 && word.endsWith('s')) get(word.dropLast(1)) else null

    /** The emoji that have every typed word, or the start of it, in their names or keywords. The best come first. */
    fun search(text: String, languages: List<Language>): List<Emoji> {
        val typed = wordsOf(fold(text))
        val total = IntArray(size)
        val used = languages.mapNotNull(names::get)
        for ((i, word) in typed.withIndex()) {
            val scores = IntArray(size)
            // All of them, as each may have found something.
            if (used.count { it.find(word, scores) } == 0 && word.length >= 4) {
                used.forEach { it.findNearly(word, scores) }
            }
            for (e in total.indices) {
                total[e] = if (scores[e] == 0 || i > 0 && total[e] == 0) 0 else total[e] + scores[e]
            }
        }
        for (language in languages) meant[language]?.let { raiseMeant(fold(text.trim()), it, total) }
        return emoji.filter { total[it.index] > 0 }.sortedByDescending { total[it.index] }
    }

    /** The words without their accents, which few people type in a search. */
    private val meant by lazy {
        words.mapValues { (_, all) -> all.entries.associateTo(TreeMap()) { fold(it.key) to it.value } }
    }

    /** Of the whole list. The names go on after the last emoji that this phone can draw. */
    private val size = maxOf((emoji.lastOrNull()?.index ?: -1) + 1, names.values.maxOfOrNull { it.size } ?: 0)

    /** What people mean by a word comes before what is only named like it. */
    private fun raiseMeant(typed: String, words: TreeMap<String, List<String>>, scores: IntArray) {
        if (typed.isEmpty()) return
        for ((word, emoji) in words.tailMap(typed)) {
            if (!word.startsWith(typed)) break
            val better = 2 * EmojiNames.BEST - minOf(word.length - typed.length, 8) * MEANT
            emoji.mapNotNull(::find).forEachIndexed { place, one ->
                val score = better - place + if (word == typed) scores.size else 0
                scores[one.index] = maxOf(scores[one.index], score)
            }
        }
    }

    private companion object {
        const val MEANT = 4
        val S_FOR_MANY = setOf(Language.ENGLISH, Language.FRENCH, Language.SPANISH, Language.PORTUGUESE)
    }
}
