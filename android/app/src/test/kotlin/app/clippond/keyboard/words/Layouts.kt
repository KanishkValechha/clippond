package app.clippond.keyboard.words

/** The letter keys of common layouts, as a phone shows them. */
object Layouts {
    val qwerty = map(0f to "qwertyuiop", 0.5f to "asdfghjkl", 1.5f to "zxcvbnm")

    private val of = mapOf(
        "de" to map(0f to "qwertzuiopü", 0f to "asdfghjklöä", 2f to "yxcvbnm"),
        "fr" to map(0f to "azertyuiop", 0f to "qsdfghjklm", 2f to "wxcvbn"),
        "es" to map(0f to "qwertyuiop", 0f to "asdfghjklñ", 1.5f to "zxcvbnm"),
    )

    fun of(language: String): LetterMap = of[language] ?: qwerty

    private fun map(vararg rows: Pair<Float, String>): LetterMap {
        val letters = ArrayList<Int>()
        val x = ArrayList<Float>()
        val y = ArrayList<Float>()
        rows.forEachIndexed { row, (start, keys) ->
            keys.forEachIndexed { i, key ->
                letters += key.code
                x += start + i + 0.5f
                y += row + 0.5f
            }
        }
        return LetterMap(letters.toIntArray(), x.toFloatArray(), y.toFloatArray())
    }
}

/** The letter whose key is nearest, as a keyboard decides it. */
fun LetterMap.nearest(x: Float, y: Float): Int {
    val row = y.toInt().coerceIn(0, 2) + 0.5f
    val i = letters.indices.filter { this.y[it] == row }.minBy { kotlin.math.abs(this.x[it] - x) }
    return letters[i]
}

/** The middle of the key that types `letter`, or of the one that it hides behind, such as e for é. */
fun LetterMap.keyFor(letter: Char): Int {
    val own = letters.indexOf(letter.lowercaseChar().code)
    return if (own >= 0) own else letters.indexOf(keysOf(letter)!![0].code)
}

/** What somebody types who leaves accents and apostrophes to the keyboard: only letters that have a key. */
fun LetterMap.bare(word: String): String = buildString {
    for (c in word) {
        if (c == '\'') continue
        if (letters.indexOf(c.lowercaseChar().code) >= 0) append(c) else keysOf(c)!!.let { append(if (c.isUpperCase()) it.uppercase() else it) }
    }
}
