package app.clippond.keyboard.keys

/**
 * Where the choices of a long press are. The first one is right above the finger, and
 * the others go on towards the middle of the screen, then into rows above.
 */
class Choices(
    val texts: List<String>,
    key: PlacedKey,
    cellWidth: Float,
    cellHeight: Float,
    boardWidth: Float,
    /** How far up there is room. */
    highest: Float,
) {
    private val columns = when {
        texts.size <= 6 -> texts.size
        else -> (texts.size + 1) / 2
    }.coerceAtMost((boardWidth / cellWidth).toInt().coerceAtLeast(1))
    private val rows = (texts.size + columns - 1) / columns
    val cellWidth = cellWidth.coerceAtMost(boardWidth / columns)
    val cellHeight = cellHeight.coerceAtMost((key.bottom - highest) / rows)
    private val toRight = key.centerX < boardWidth / 2

    val width = columns * this.cellWidth
    val height = rows * this.cellHeight
    val left = when {
        toRight -> key.centerX - this.cellWidth / 2
        else -> key.centerX + this.cellWidth / 2 - width
    }.coerceIn(0f, boardWidth - width)
    /** Above the key, or over it if there are too many. */
    val top = (key.top - height).coerceAtLeast(highest)
    private val bottom = top + height
    private val keyBottom = key.bottom

    /** -1 if none is meant. */
    var chosen = 0
        private set

    fun moveTo(x: Float, y: Float) {
        if (y > keyBottom + cellHeight) {
            chosen = -1
            return
        }
        val column = ((x - left) / cellWidth).toInt().coerceIn(0, columns - 1)
        val row = if (y >= bottom) 0 else ((bottom - y) / cellHeight).toInt().coerceIn(0, rows - 1)
        chosen = at(column, row).coerceAtMost(texts.lastIndex)
    }

    fun columnOf(i: Int) = (i % columns).let { if (toRight) it else columns - 1 - it }
    fun rowOf(i: Int) = i / columns

    private fun at(column: Int, row: Int) = row * columns + if (toRight) column else columns - 1 - column
}
