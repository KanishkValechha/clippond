package app.clippond.keyboard.words

import java.io.File

/** The word lists of the app, opened once for all tests. */
object TestLists {
    val languages = listOf("en", "de", "fr", "es", "it", "pt")
    private val app = File(System.getProperty("app") ?: ".")
    private val lists = HashMap<String, WordList>()

    fun list(language: String): WordList =
        lists.getOrPut(language) { Quality.list(File(app, "src/main/assets/words/$language.bin")) }

    /** An engine with the usual layout of its first language, and nothing learned unless `learned` says so. */
    fun engine(vararg languages: String, learned: LearnedWords = LearnedWords(File("nothing/here"))): WordEngine =
        WordEngine(languages.map(::list), learned).apply { letters = Layouts.of(languages[0]) }

    /** Sentences that the lists weren't made from. After the tab comes who wrote it. */
    fun heldOut(language: String): List<List<String>> =
        File(app, "../words/held-out/$language.txt").readLines().filter { !it.startsWith("#") && it.isNotBlank() }
            .map { Quality.sentence(it.substringBefore('\t'), list(language)) }
}
