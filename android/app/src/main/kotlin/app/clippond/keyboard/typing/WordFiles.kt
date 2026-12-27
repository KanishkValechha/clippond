package app.clippond.keyboard.typing

import android.content.Context
import android.util.Log
import app.clippond.keyboard.keys.Language
import app.clippond.keyboard.words.WordList
import java.io.FileInputStream
import java.io.IOException
import java.nio.channels.FileChannel

/** The word lists that come with the app. They are read in place, and take no memory of ours. */
class WordFiles(context: Context) {
    private val assets = context.assets
    private val opened = HashMap<Language, WordList>()

    /** Without those that can't be read. */
    fun open(languages: List<Language>): List<WordList> = languages.filter { it.hasWords }.mapNotNull { language ->
        opened[language] ?: try {
            open("words/${language.tag}.bin").also { opened[language] = it }
        } catch (e: IOException) {
            without(language, e)
        } catch (e: RuntimeException) {
            without(language, e)
        }
    }

    private fun open(name: String) = assets.openFd(name).use { file ->
        FileInputStream(file.fileDescriptor).channel.use {
            WordList(it.map(FileChannel.MapMode.READ_ONLY, file.startOffset, file.declaredLength))
        }
    }

    private fun without(language: Language, why: Exception): WordList? {
        Log.w("Clippond", "no words for ${language.tag}: ${why.javaClass.simpleName}")
        return null
    }
}
