package app.clippond.keyboard.words

/**
 * A touch on a letter key. `x` and `y` are measured from the top left of the letters,
 * in widths of a letter key and heights of a row. They are NaN if only the letter is known.
 */
class Touch(val letter: Int, val x: Float = Float.NaN, val y: Float = Float.NaN)

/** Where the middle of each letter key is, in the same units. */
class LetterMap(val letters: IntArray, val x: FloatArray, val y: FloatArray)

/** `correction` is set if it should replace what was typed at the next space. The best word comes first. */
class Suggestions(val words: List<String>, val correction: String?)

/** Finds words for touches and swipes. One thread at a time. */
class WordEngine(private val lists: List<WordList>, private val learned: LearnedWords) {
    private var keys = LetterKeys(LetterMap(IntArray(0), FloatArray(0), FloatArray(0)))
    var letters = LetterMap(IntArray(0), FloatArray(0), FloatArray(0))
        set(value) {
            field = value
            keys = LetterKeys(value)
        }

    private val contexts = lists.map(::Context)
    private val languages = Languages(contexts)
    private val search = Search(contexts, learned)
    private val spaces = MissingSpaces(contexts, search.touches)
    private val unknown = UnknownWords(contexts)
    private val swipes = SwipeSearch(contexts)
    private val following = Following(contexts)
    private val spelledByEar = lists.any { it.isSpelledByEar }

    init {
        learned.listed = ::listed
    }

    private fun listed(word: String): String? = forms(word).firstOrNull { form -> lists.any { it.contains(form) } }

    /**
     * `before` holds the last words of the same sentence, the nearest one last. Without `personal`,
     * no learned word is offered, but one that was typed is still not taken for a mistake.
     */
    fun suggest(touches: List<Touch>, before: List<String>, personal: Boolean = true): Suggestions {
        val typed = buildString { touches.forEach { appendCodePoint(it.letter) } }
        // What comes before a hyphen is finished.
        val from = typed.lastIndexOf('-') + 1
        if (from > 0 && typed.length == touches.size) {
            val start = typed.substring(0, from)
            val rest = suggest(touches.subList(from, touches.size), before, personal)
            return Suggestions(rest.words.map { start + it }, rest.correction?.let { start + it })
        }
        if (!readTouches(touches)) return NOTHING
        return searching(before, personal) {
            search.run()
            choose(typed.replace('’', '\''), before)
        }
    }

    private fun readTouches(touches: List<Touch>): Boolean {
        search.touches.clear()
        for (touch in touches) {
            if (touch.letter == '\''.code || touch.letter == '’'.code) continue
            if (touch.letter > 0xFFFF) return false
            val spelled = keysOf(touch.letter.toChar()) ?: return false
            for (key in spelled) if (!search.touches.add(key - 'a', touch.x, touch.y, keys)) return false
        }
        return search.touches.count > 0
    }

    private fun choose(typed: String, before: List<String>): Suggestions {
        val insideSentence = before.isNotEmpty()
        val case = Case.of(typed)
        val whole = found(search.whole, typed, insideSentence)
        for (pair in spaces.find()) {
            if (!mayShow(pair.first) || !mayShow(pair.second)) continue
            whole.merge(case.apply(pair.first) + " " + if (case == Case.ALL) pair.second.uppercase() else pair.second, pair.score, ::minOf)
        }
        val longer = found(search.longer, typed, insideSentence)
        val words = (whole + longer).entries.sortedBy { minOf(it.value, whole[it.key] ?: it.value) }.map { it.key }.take(SHOWN)
        val first = whole.entries.minByOrNull { it.value } ?: return Suggestions(words, null)
        if (case == Case.MIXED || first.key == typed) return Suggestions(words, null)
        if (knows(typed)) {
            // The capital of a sentence's first word says nothing, unless a list has it as a name.
            val isPlain = case == Case.SMALL || case == Case.FIRST && !insideSentence && lists.none { it.contains(typed) }
            val slipped = spelledByEar && isPlain && isSlip(typed, first.key, whole)
            return if (slipped) Suggestions(listOf(first.key) + (words - first.key), first.key) else Suggestions(words, null)
        }

        val offCentre = search.touches.asTyped()
        val asTyped = offCentre + unknown.cost(typed, insideSentence)
        // "In" often follows "there", but "there im" only lacks its apostrophe.
        val sameLetters = whole.entries.filter { keysOf(it.key) == keysOf(typed) }.minByOrNull { it.value }?.takeIf {
            val lead = if (it.key.equals(typed, ignoreCase = true)) 0f else ONLY_MARKS
            it.value < asTyped && it.value <= first.value + lead
        }
        val best = sameLetters ?: first
        val sure = if (sameLetters != null) {
            true
        } else if (typed.length == 1 || case == Case.ALL && before.lastOrNull()?.let { Case.of(it) } != Case.ALL) {
            // A letter alone, or an abbreviation, unless everything is in capitals.
            false
        } else {
            val others = whole.filterKeys { it != best.key }.values
            Sureness.of(best.key, best.value, others, typed, asTyped, offCentre) > Sureness.ENOUGH
        }
        if (!sure || isOtherSpelling(typed, best.key)) return Suggestions(words, null)
        return Suggestions(listOf(best.key) + (words - best.key), best.key)
    }

    /**
     * Whether a word that a list has is a slip all the same. With two languages and many spellings there is a rare word
     * near every common one: "gata" beside "gaya". So the best word has to be far more likely.
     */
    private fun isSlip(typed: String, best: String, scores: Map<String, Float>): Boolean {
        if (typed.length < 2 || forms(typed).any(learned::knows) || !mayShow(typed) || isOtherSpelling(typed, best)) return false
        // It isn't among them if there are many better ones.
        val asTyped = scores[typed] ?: Float.MAX_VALUE
        return asTyped - scores.getValue(best) >= SLIP
    }

    /**
     * Whoever writes "theek" or "thk" doesn't want it changed to "thik". Names only get their capital, and a word that
     * is in another list too has a right spelling there.
     */
    private fun isOtherSpelling(typed: String, word: String): Boolean {
        if (!spelledByEar || Case.of(word) != Case.of(typed) || word.equals(typed, ignoreCase = true)) return false
        val small = word.lowercase()
        if (soundOf(word) != soundOf(typed) && !leavesOutVowels(typed.lowercase(), small)) return false
        // "Bas" is a name in English, but at the start of a sentence it is "bas".
        val isName = lists.none { it.isSpelledByEar && it.contains(small) }
        return lists.none { !it.isSpelledByEar && (it.contains(small) || isName && it.contains(word)) }
    }

    /** The words as they should be written, with their scores. */
    private fun found(best: Best, typed: String, insideSentence: Boolean): HashMap<String, Float> {
        val words = HashMap<String, Float>()
        val case = Case.of(typed)
        for (i in 0 until best.count) {
            val source = best.source[i]
            var plain = if (source == search.learnedSource) {
                search.learnedNow[best.word[i]].word
            } else {
                lists[source].spell(best.keys, i * LONGEST, best.lengths[i], best.word[i])
            }
            if (best.front[i] != Best.NO_FRONT) plain = lists[source].text(lists[source].place(best.front[i])) + plain
            if (!mayShow(plain)) continue
            var score = best.scores[i] + markCost(typed, plain)
            if (best === search.whole && '\'' in plain && '\'' !in typed && keysOf(plain) != keysOf(typed)) score += SECOND_MISTAKE
            if (insideSentence && case == Case.FIRST && plain[0].isLowerCase()) score += NOT_A_NAME
            // Justiça is a name of its own, but who types small letters means justiça.
            if (typed.isNotEmpty() && case == Case.SMALL && plain[0].isUpperCase() && lists.any { it.contains(plain.lowercase()) }) score += NO_CAPITAL
            words.merge(case.apply(plain), score, ::minOf)
        }
        return words
    }

    /** Not what somebody removed, nor vulgar words, not even learned ones. l' and dell' only start words. */
    private fun mayShow(word: String): Boolean {
        if (learned.isBlocked(word)) return false
        // Lund is a town in English, but nobody who writes Hinglish wants to see it.
        if (lists.any { it.isSpelledByEar && it.hides(word.lowercase()) }) return false
        fun find(word: String) = lists.mapNotNull { list -> list.find(word).takeIf { it >= 0 }?.let { list to it } }
        // Somebody may have taught it with capitals that no list has.
        val known = find(word).ifEmpty { find(word.lowercase()) }
        return known.isEmpty() || known.any { (list, number) -> !list.isHidden(list.place(number)) && number !in list.fronts }
    }

    /** Accents and apostrophes are free to leave out, but those that somebody did type are meant. */
    private fun markCost(typed: String, word: String): Float {
        var cost = 0f
        for (letter in typed) {
            val small = letter.lowercaseChar()
            if (small !in 'a'..'z' && small !in word && !keys.hasOwn(small)) cost += MARK_IGNORED
        }
        return cost
    }

    /** What may come next, before anything of it is typed. */
    fun next(before: List<String>, personal: Boolean = true): List<String> =
        searching(before, personal) { following.words(search).filter(::mayShow).take(SHOWN) }

    /** `path` holds x and y in turn. The best word comes first. */
    fun swipe(path: FloatArray, before: List<String>, personal: Boolean = true): List<String> {
        if (!swipes.load(path, keys)) return emptyList()
        return searching(before, personal) {
            swipes.run(search.learnedNow, search::learnedCost)
            found(swipes.best, "", false).entries.sortedBy { it.value }.map { it.key }.take(SHOWN)
        }
    }

    /** Whatever happens, no learned word is left here that may be erased before the next search. */
    private inline fun <T> searching(before: List<String>, personal: Boolean, what: () -> T): T = try {
        languages.load(before)
        search.load(before, personal)
        what()
    } finally {
        search.forgetLearned()
    }

    /** Whether `word` is one, in this case or as it could be at the start of a sentence. */
    fun knows(word: String): Boolean {
        val plain = word.replace('’', '\'')
        return listed(plain) != null || forms(plain).any(learned::knows)
    }

    /** The ways a list may write a word that somebody wrote with these capitals. */
    private fun forms(word: String): List<String> = when (Case.of(word)) {
        Case.SMALL, Case.MIXED -> listOf(word)
        Case.FIRST -> listOf(word, word.lowercase())
        Case.ALL -> listOf(word, word.lowercase(), Case.FIRST.apply(word.lowercase()))
    }

    private companion object {
        val NOTHING = Suggestions(emptyList(), null)
        const val SHOWN = 8
        const val MARK_IGNORED = 3f

        /** An apostrophe left out is no mistake by itself, but makes one with a wrong letter less likely: helo is hello, not he'll. */
        const val SECOND_MISTAKE = 1.5f
        const val NOT_A_NAME = 4f
        /** So much less likely may a word be that only needs an accent or an apostrophe. */
        const val ONLY_MARKS = 3f
        const val NO_CAPITAL = 2.5f

        /** So much better must another word fit for a word of a list to be a slip. */
        const val SLIP = 4f
    }
}
