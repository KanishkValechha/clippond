package app.clippond.keyboard.keys

import app.clippond.keyboard.settings.Shape
import app.clippond.keyboard.words.LetterMap

/** A key and the part of the board where a touch means it. In pixels. */
data class PlacedKey(val key: Key, val left: Float, val top: Float, val right: Float, val bottom: Float) {
    val centerX get() = (left + right) / 2
    val centerY get() = (top + bottom) / 2

    fun has(x: Float, y: Float) = x >= left && x < right && y >= top && y < bottom

    /** 0 inside of it. */
    fun distance(x: Float, y: Float): Float {
        val dx = maxOf(left - x, x - right, 0f)
        val dy = maxOf(top - y, y - bottom, 0f)
        return dx * dx + dy * dy
    }
}

/** Keys with their places. There is no gap between them, so that no touch is lost. */
class Board(val keys: List<PlacedKey>, val width: Float, val height: Float, private val rowHeight: Float) {
    private val letterKeys = keys.filter { it.key.isLetter }
    private val lettersTop = letterKeys.minOfOrNull { it.top } ?: 0f
    private val lettersLeft = letterKeys.minOfOrNull { it.left } ?: 0f
    val letterWidth = letterKeys.minOfOrNull { it.right - it.left } ?: (width / 10)

    fun at(x: Float, y: Float): PlacedKey =
        keys.firstOrNull { it.has(x, y) } ?: keys.minBy { it.distance(x, y) }

    /** The letters as the word engine wants them. */
    val letters by lazy {
        LetterMap(
            IntArray(letterKeys.size) { (letterKeys[it].key.does as Does.Type).text.codePointAt(0) },
            FloatArray(letterKeys.size) { inWidths(letterKeys[it].centerX) },
            FloatArray(letterKeys.size) { inRows(letterKeys[it].centerY) },
        )
    }

    fun inWidths(x: Float) = (x - lettersLeft) / letterWidth
    fun inRows(y: Float) = (y - lettersTop) / rowHeight

    companion object {
        /** How much of the width the keys take for one hand. */
        const val ONE_HAND = 0.84f
        /** The part of the width that stays free in the middle when the keys are split. */
        private const val GAP = 0.22f

        fun place(rows: List<Row>, width: Float, height: Float, shape: Shape = Shape.FULL): Board {
            val rowHeight = height / rows.sumOf { it.height.toDouble() }.toFloat()
            val across = rows.maxOf { row -> row.keys.sumOf { it.width.toDouble() } }.toFloat()
            var top = 0f
            val keys = rows.flatMap { row ->
                val bottom = top + row.height * rowHeight
                val placed = when (shape) {
                    Shape.SPLIT -> split(row, across, width, top, bottom)
                    else -> row(row, across, 0f, width, top, bottom)
                }
                top = bottom
                placed
            }
            return Board(keys, width, height, rowHeight)
        }

        private fun row(row: Row, across: Float, left: Float, width: Float, top: Float, bottom: Float): List<PlacedKey> {
            val taken = row.keys.sumOf { it.width.toDouble() }.toFloat()
            val stretches = row.keys.any { it.width == 0f }
            val unit = width / across
            // Without a letter or a space bar, there is nothing to leave free at the sides.
            var x = left + if (stretches || !row.letters) 0f else (across - taken) * unit / 2
            val own = if (stretches || row.letters) unit else width / taken
            return row.keys.map { key ->
                val wide = if (key.width == 0f) (across - taken) * unit else key.width * own
                PlacedKey(key, x, top, x + wide, bottom).also { x += wide }
            }
        }

        /** Half of the keys at each side. The space bar is there twice. */
        private fun split(row: Row, across: Float, width: Float, top: Float, bottom: Float): List<PlacedKey> {
            val half = width * (1 - GAP) / 2
            val (first, second) = halves(row.keys, across)
            fun side(keys: List<Key>, left: Float): List<PlacedKey> {
                var x = left
                val sum = keys.sumOf { it.width.toDouble() }.toFloat()
                return keys.map { key ->
                    val wide = key.width / sum * half
                    PlacedKey(key, x, top, x + wide, bottom).also { x += wide }
                }
            }
            return side(first, 0f) + side(second, width - half)
        }

        private fun halves(keys: List<Key>, across: Float): Pair<List<Key>, List<Key>> {
            val space = keys.indexOfFirst { it.width == 0f }
            if (space >= 0) {
                fun filled(part: List<Key>): Key {
                    val rest = across / 2 - part.sumOf { it.width.toDouble() }.toFloat()
                    return keys[space].copy(width = rest.coerceAtLeast(1f))
                }
                val before = keys.take(space)
                val after = keys.drop(space + 1)
                return (before + filled(before)) to (listOf(filled(after)) + after)
            }
            val middle = keys.sumOf { it.width.toDouble() } / 2
            var sum = 0.0
            val cut = keys.indexOfFirst { sum += it.width; sum >= middle - 0.01 } + 1
            return keys.take(cut) to keys.drop(cut)
        }
    }
}
