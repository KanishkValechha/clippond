package app.clippond.keyboard.words

import app.clippond.keyboard.keys.Language
import java.io.File

/** The word lists of the app, opened once for all tests. */
object TestLists {
    val languages = Language.entries.filter { it.hasWords }.map { it.tag }
    private val app = File(System.getProperty("app") ?: ".")
    private val lists = HashMap<String, WordList>()

    fun list(language: String): WordList =
        lists.getOrPut(language) { Quality.list(File(app, "src/main/assets/words/$language.bin")) }

    /** Those that the keyboard uses for a language. */
    private fun listsFor(language: String) =
        Language.entries.first { it.tag == language }.wordsFrom.map { list(it.tag) }

    /** The vulgar words of Hinglish, which nobody has to see who only reads the file. */
    fun hiddenInHinglish(): List<String> =
        File(app, "../words/hinglish/hidden.txt").readLines().filter { !it.startsWith("#") }.flatMap { it.split(' ') }
            .filter { it.isNotEmpty() }.map { word -> word.map { 'a' + (it - 'a' + 13) % 26 }.joinToString("") }

    /** An engine with the usual layout of its first language, and nothing learned unless `learned` says so. */
    fun engine(vararg languages: String, learned: LearnedWords = LearnedWords(File("nothing/here"))): WordEngine =
        WordEngine(languages.flatMap(::listsFor).distinct(), learned).apply { letters = Layouts.of(languages[0]) }

    /** Sentences that the lists weren't made from. After the tab comes who wrote it. */
    fun heldOut(language: String): List<List<String>> =
        File(app, "../words/held-out/$language.txt").readLines().filter { !it.startsWith("#") && it.isNotBlank() }
            .map { Quality.sentence(it.substringBefore('\t'), listsFor(language)) }
}
