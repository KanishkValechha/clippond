package app.clippond.keyboard.emoji

import android.content.Context
import app.clippond.keyboard.keys.Language
import java.util.Locale
import java.util.TreeMap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** Reads what the app ships about emoji, and only as much as is needed. One for the whole process. */
class EmojiFinder internal constructor(private val context: Context, private val font: EmojiFont) {
    constructor(context: Context) : this(context, EmojiFont(context))

    private val _book = MutableStateFlow<EmojiBook?>(null)
    private val reading = Mutex()

    /** Null until something is loaded. */
    val book = _book.asStateFlow()

    /** Enough for [forWord] and to show the panel. */
    suspend fun load(languages: List<Language>) = read { book ->
        val words = languages.filter { it.hasWords }.associateWith { book.words[it] ?: readWords(it) }
        EmojiBook(book.emoji, words, book.names)
    }

    /** Also what the search and TalkBack need. */
    suspend fun loadNames(languages: List<Language>) {
        load((languages + Language.ENGLISH).distinct())
        read { book ->
            val names = (languages + Language.ENGLISH + spoken())
                .associateWith { book.names[it] ?: EmojiNames.parse(lines("names-${it.tag}.txt")) }
            EmojiBook(book.emoji, book.words, names)
        }
    }

    /**
     * The emoji for a typed word, such as 🍕 for "pizza". None unless it is clear, and
     * none before [load] is done. `form` picks the skin tone, see [EmojiHistory.formOf].
     */
    fun forWord(word: String, languages: List<Language>, form: (Emoji) -> String = Emoji::text): List<String> =
        book.value?.forWord(word, languages).orEmpty().map(form)

    private suspend fun read(more: (EmojiBook) -> EmojiBook) = withContext(Dispatchers.IO) {
        reading.withLock {
            _book.value = more(_book.value ?: EmojiBook(font.drawable(EmojiList.parse(lines("list.txt")))))
        }
    }

    private fun readWords(language: Language) = lines("words-${language.tag}.txt")
        .associateTo(TreeMap()) { line ->
            line.substringBefore('\t') to line.substringAfter('\t').split(' ').filter(String::isNotEmpty)
        }

    private fun lines(file: String) = context.assets.open("emoji/$file").bufferedReader().use { it.readLines() }

    companion object {
        /** What TalkBack speaks. */
        fun spoken(): Language = Language.of(Locale.getDefault()) ?: Language.ENGLISH
    }
}
