package app.clippond.keyboard.words

/** The best few words found so far, without making objects while searching. A lower score is better. */
internal class Best(private val most: Int) {
    var count = 0
        private set
    val scores = FloatArray(most)
    val touching = FloatArray(most)
    val source = IntArray(most)
    val word = IntArray(most)
    val lengths = IntArray(most)

    /** The word that is joined in front of this one, such as l', or [NO_FRONT]. */
    val front = IntArray(most)
    val keys = ByteArray(most * LONGEST)

    /** Only a score below this gets in. */
    var limit = 0f
        private set

    fun clear(limit: Float) {
        count = 0
        this.limit = limit
    }

    /** Offers a word: `word` of the list `source`, and the part of its score that comes from the touches. */
    fun offer(score: Float, touchCost: Float, source: Int, word: Int, keys: ByteArray, from: Int, length: Int, front: Int = NO_FRONT) {
        if (score >= limit) return
        for (i in 0 until count) {
            if (this.word[i] == word && this.source[i] == source && this.front[i] == front) {
                if (scores[i] <= score) return
                remove(i)
                break
            }
        }
        var at = if (count == most) most - 1 else count++
        while (at > 0 && scores[at - 1] > score) {
            move(at - 1, at)
            at--
        }
        scores[at] = score
        touching[at] = touchCost
        this.source[at] = source
        this.word[at] = word
        lengths[at] = length
        this.front[at] = front
        keys.copyInto(this.keys, at * LONGEST, from, from + length)
        if (count == most) limit = minOf(limit, scores[most - 1])
    }

    private fun remove(at: Int) {
        for (i in at + 1 until count) move(i, i - 1)
        count--
    }

    private fun move(from: Int, to: Int) {
        scores[to] = scores[from]
        touching[to] = touching[from]
        source[to] = source[from]
        word[to] = word[from]
        lengths[to] = lengths[from]
        front[to] = front[from]
        keys.copyInto(keys, to * LONGEST, from * LONGEST, from * LONGEST + lengths[from])
    }

    companion object {
        const val NO_FRONT = -1
    }
}
