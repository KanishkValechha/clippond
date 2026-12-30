package app.clippond.keyboard.typing

/** The text field of the app, as far as typing needs it. */
interface Editor {
    /** Null if the app doesn't answer. */
    fun beforeOrNull(length: Int): String?
    fun before(length: Int): String = beforeOrNull(length).orEmpty()
    fun after(length: Int): String
    val hasSelection: Boolean
    /** Some apps never say where their cursor is, or only later. */
    val knowsCursor: Boolean
    /** The cursor is known to be at the very start of the text. */
    val isAtStart: Boolean

    /**
     * Shows this as the word that is being typed, in place of what it was. False if the
     * app doesn't keep that apart. The text is right then, but the word is finished.
     */
    fun compose(text: String): Boolean
    /** Puts this in place of the word that is being typed, or of what is selected. */
    fun commit(text: String)
    /** Leaves the word as it is. */
    fun finishComposing()
    /** This stands right before the cursor, and becomes the word that is being typed. False if the app refuses. */
    fun composeBefore(word: String): Boolean
    fun deleteBefore(length: Int)
    /** Marks so many characters before the cursor. */
    fun selectBefore(length: Int)
    /** False if the cursor is at that end of the text already. */
    fun canMove(steps: Int): Boolean
    /** Moves by characters as a reader sees them, and stays inside the text. False if it didn't move. */
    fun moveCursor(steps: Int): Boolean
    /** For fields that want keys. */
    fun press(keyCode: Int)
    /** The keys that type this, as far as there are any. */
    fun pressFor(text: String)
    /** What the enter key does here, other than a new line. */
    fun enterAction()

    /** Whether the next letter should be a capital, as far as the field is concerned. */
    fun wantsCapital(): Boolean

    /** The app shows all of it at once. */
    fun together(what: () -> Unit)
}
