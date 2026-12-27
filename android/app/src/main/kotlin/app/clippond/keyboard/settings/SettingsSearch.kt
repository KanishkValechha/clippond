package app.clippond.keyboard.settings

import java.text.Normalizer

/** The settings that have every word of `query`, by page. `text` reads a string resource. */
fun search(query: String, text: (Int) -> String): Map<KeyboardPage, List<Setting>> {
    val words = plain(query).split(' ').filter { it.isNotEmpty() }
    if (words.isEmpty()) return emptyMap()
    return allSettings.mapValues { (page, groups) ->
        groups.flatMap { it.settings.asList() }.filter { setting ->
            val said = listOfNotNull(setting.name, setting.note, setting.alsoCalled, page.title)
                .joinToString(" ") { plain(text(it)) }
            words.all { it in said }
        }
    }.filterValues { it.isNotEmpty() }
}

/** Without capitals and accents. */
private fun plain(text: String) =
    Normalizer.normalize(text.lowercase(), Normalizer.Form.NFD).replace(marks, "")

private val marks = Regex("\\p{Mn}+")
