package app.clippond.keyboard

import android.app.KeyguardManager
import android.content.ClipboardManager
import android.graphics.Rect
import android.inputmethodservice.InputMethodService
import android.os.Bundle
import android.view.View
import android.view.WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InlineSuggestionsRequest
import android.view.inputmethod.InlineSuggestionsResponse
import android.view.inputmethod.InputMethodManager
import android.widget.Toast
import app.clippond.R
import app.clippond.app
import app.clippond.keyboard.bar.Autofill
import app.clippond.keyboard.bar.Bar
import app.clippond.keyboard.bar.BarListener
import app.clippond.keyboard.bar.JustCopied
import app.clippond.keyboard.bar.Pasted
import app.clippond.keyboard.clips.isUnlocked
import app.clippond.keyboard.clips.unlocked
import app.clippond.keyboard.keys.AboveKeys
import app.clippond.keyboard.keys.EditKey
import app.clippond.keyboard.keys.KeyPad
import app.clippond.keyboard.keys.Language
import app.clippond.keyboard.keys.Page
import app.clippond.keyboard.look.Colors
import app.clippond.keyboard.look.WHITE
import app.clippond.keyboard.look.blackOrWhite
import app.clippond.keyboard.look.colorsFor
import app.clippond.keyboard.panel.Panel
import app.clippond.keyboard.panel.PanelOwner
import app.clippond.keyboard.panel.Panels
import app.clippond.keyboard.settings.KeyboardPhoto
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.settings.Shape
import app.clippond.keyboard.settings.Tool
import app.clippond.keyboard.settings.forView
import app.clippond.keyboard.settings.keyboardSettingsIntent
import app.clippond.keyboard.typing.BackgroundWords
import app.clippond.keyboard.typing.ConnectionEditor
import app.clippond.keyboard.typing.Editing
import app.clippond.keyboard.typing.Enter
import app.clippond.keyboard.typing.Field
import app.clippond.keyboard.typing.FieldKind
import app.clippond.keyboard.typing.Moved
import app.clippond.keyboard.typing.Offer
import app.clippond.keyboard.typing.Typist
import app.clippond.keyboard.typing.VoiceTyping
import app.clippond.keyboard.typing.WordFiles
import app.clippond.keyboard.words.WordEngine
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/**
 * The keyboard as Android sees it. It connects the parts, and tells them what Android
 * says about the text field. It runs for as long as the keyboard is the chosen one,
 * whether it shows or not, and notices what is copied all that time.
 */
class KeyboardService : InputMethodService() {
    private val scope = MainScope()
    private val settings get() = app.keyboardSettings.now.value

    private val editor = ConnectionEditor { currentInputConnection }
    private val words by lazy {
        BackgroundWords { if (isUnlocked()) app.learnedWords else null }
    }
    private val typist by lazy {
        Typist(editor, words, System::currentTimeMillis, { settings }, ::showOffer) { shown?.keys?.setShift(it) }
    }
    private val editing = Editing(editor) { currentInputConnection }
    private val voice by lazy { VoiceTyping(this) }
    private val autofill by lazy { Autofill(this) }
    private val justCopied by lazy { JustCopied(this) { app.clipHistory.removedUntil } }
    private val panelOwner = PanelOwner()
    private val panels by lazy { panels() }
    private val commands by lazy { KeyCommands(typist, editing, panels.search, more) }

    /** What was made for the settings as they are now. */
    private class Shown(val frame: KeyboardFrame, val keys: KeyPad, val colors: Colors) {
        val bar get() = frame.bar
    }
    private var shown: Shown? = null
    private var field = Field()
    private var hidden = true
    private val floating = FloatingPlace()
    private val copies = ClipboardManager.OnPrimaryClipChangedListener { showCopied() }

    override fun onCreate() {
        // The window is made in there.
        setTheme(R.style.Theme_Clippond_Keyboard)
        super.onCreate()
        window.window?.setDecorFitsSystemWindows(false)
        _isRunning.value = true
        // It has to see that we are in use, to notice when we no longer are.
        app.keyboardSetup.look()
        app.copyWatcher.start()
        followSettings()
        scope.launch {
            unlocked().first { it }
            app.keyboardSettings.now.map { it.wordLanguages() }.distinctUntilChanged().collect(::openWords)
        }
    }

    override fun onDestroy() {
        app.copyWatcher.stop()
        shown?.keys?.cancel()
        panels.close()
        panelOwner.destroy()
        scope.cancel()
        words.close()
        _isRunning.value = false
        super.onDestroy()
    }

    private fun followSettings() = scope.launch {
        app.keyboardSettings.now.map { it.forView() }.distinctUntilChanged().drop(1).collect {
            val before = shown ?: return@collect
            before.keys.cancel()
            panels.close()
            setInputView(onCreateInputView())
            if (!isInputViewShown) return@collect
            startKeys()
            // Some of what they decide holds for a whole word.
            startTyping()
        }
    }

    private fun openWords(languages: List<Language>) {
        val files = WordFiles(this)
        words.open { WordEngine(files.open(languages), app.learnedWords) }
        scope.launch { app.emoji.load(languages) }
    }

    // The window

    override fun onCreateInputView(): View {
        val colors = colorsFor(this, settings)
        val above = AboveKeys(this, colors, settings.textSize / 100f)
        val keys = KeyPad(this, settings, colors, above, commands)
        keys.onLetters = { words.use(it.letters) }
        val photo = if (settings.photo) KeyboardPhoto(this).read() else null
        val bar = Bar(this, colors, settings.tools, barListener)
        val frame = KeyboardFrame(this, settings, colors, keys, bar, photo, floating) { shape ->
            app.keyboardSettings.change { copy(shape = shape) }
        }
        shown = Shown(frame, keys, colors)
        window.window?.let { window ->
            panelOwner.attachTo(window.decorView)
            window.insetsController?.setSystemBarsAppearance(
                // Its buttons are at the bottom.
                if (blackOrWhite(colors.lower) == WHITE) 0 else APPEARANCE_LIGHT_NAVIGATION_BARS,
                APPEARANCE_LIGHT_NAVIGATION_BARS,
            )
        }
        return frame
    }

    /** In landscape, Android would hide the app behind a text field of its own. */
    override fun onEvaluateFullscreenMode() = false

    override fun onComputeInsets(outInsets: Insets) {
        super.onComputeInsets(outInsets)
        val frame = shown?.frame ?: return
        if (settings.shape != Shape.FLOATING || !isInputViewShown) return
        // The app keeps its whole height, and every touch that isn't on the keyboard.
        val bounds = Rect().also(frame::bounds)
        val bottom = window.window?.decorView?.height ?: bounds.bottom
        outInsets.contentTopInsets = bottom
        outInsets.visibleTopInsets = bottom
        outInsets.touchableInsets = Insets.TOUCHABLE_INSETS_REGION
        outInsets.touchableRegion.set(bounds)
    }

    override fun onWindowShown() {
        super.onWindowShown()
        panelOwner.setVisible(true)
        getSystemService(ClipboardManager::class.java).addPrimaryClipChangedListener(copies)
    }

    override fun onWindowHidden() {
        super.onWindowHidden()
        getSystemService(ClipboardManager::class.java).removePrimaryClipChangedListener(copies)
        hidden = true
        justCopied.forget()
        shown?.keys?.cancel()
        panels.close()
        panelOwner.setVisible(false)
    }

    // The text field

    override fun onStartInputView(info: EditorInfo, restarting: Boolean) {
        super.onStartInputView(info, restarting)
        hidden = false
        val before = field
        field = Field.of(info).let {
            // Whoever holds a locked phone may not be its owner, and words can tell a lot.
            if (isLocked()) it.copy(suggests = false, corrects = false, learns = false, private = true) else it
        }
        editing.selecting = false
        editor.begin(info, field)
        // An app may start the same field again after every letter.
        if (!restarting) shown?.keys?.cancel()
        if (!restarting || field.private != before.private) panels.close()
        shown?.bar?.reset()
        startKeys()
        startTyping()
    }

    private fun startTyping() {
        val language = languageNow()
        // Without words of its own, those of another language would only be in the way.
        typist.start(field.copy(suggests = field.suggests && language.hasWords), language.locale)
        // What a panel puts in would take the place of a word that was taken up again.
        if (panels.open != null) typist.stop()
    }

    /** The keys for the field, or for the search of a panel. */
    private fun showKeys() {
        val searching = panels.search.active
        shown?.keys?.start(if (searching) SEARCH else field, languageNow(), hasCursor = !searching)
    }

    private fun startKeys() {
        val now = shown ?: return
        showKeys()
        now.keys.setShift(typist.shift)
        now.bar.setPrivate(settings.private)
        showCopied()
    }

    override fun onFinishInputView(finishingInput: Boolean) {
        super.onFinishInputView(finishingInput)
        shown?.keys?.cancel()
        typist.stop()
        autofill.forget()
    }

    override fun onUpdateSelection(oldStart: Int, oldEnd: Int, start: Int, end: Int, wordStart: Int, wordEnd: Int) {
        super.onUpdateSelection(oldStart, oldEnd, start, end, wordStart, wordEnd)
        if (!isInputViewShown) return
        when (editor.cursorMoved(start, end, wordEnd)) {
            Moved.BY_US -> Unit
            Moved.WORD_LOST -> typist.lostWord()
            // What a panel puts in would take the place of a word that is being typed.
            Moved.ELSEWHERE -> if (panels.open != null) typist.stop() else typist.moved()
        }
    }

    /** Of the languages somebody chose, one whose letters this field can take. */
    private fun languageNow(): Language {
        val now = settings
        val chosen = now.language?.takeIf { it in now.languages } ?: now.languages.first()
        val latin = field.kind != FieldKind.PASSWORD && field.kind != FieldKind.EMAIL && field.kind != FieldKind.WEB
        return when {
            latin || chosen.isLatin -> chosen
            else -> now.languages.firstOrNull { it.isLatin } ?: Language.ENGLISH
        }
    }

    private fun isLocked() = getSystemService(KeyguardManager::class.java).isDeviceLocked

    // The password manager

    override fun onCreateInlineSuggestionsRequest(uiExtras: Bundle): InlineSuggestionsRequest =
        autofill.request(shown?.colors ?: colorsFor(this, settings))

    override fun onInlineSuggestionsResponse(response: InlineSuggestionsResponse): Boolean {
        autofill.show(response) { shown?.bar?.fill(it) }
        return true
    }

    // The bar

    private fun showOffer(offer: Offer) {
        val bar = shown?.bar ?: return
        val word = typist.word
        if (offer.words.isEmpty() || word.isEmpty()) return bar.offer(offer)
        val private = field.private || settings.private
        val drawn = app.emoji.forWord(word, settings.languages) {
            if (private) it.inTone(settings.skinTone) else app.emojiHistory.formOf(it, settings.skinTone)
        }
        bar.offer(offer.copy(words = offer.words + drawn))
    }

    private fun showCopied() {
        // Nobody would see it, and it may be private.
        if (hidden) return
        val offers = settings.offerCopied && !isLocked()
        if (!offers) justCopied.forget()
        shown?.bar?.offerCopied(if (offers) justCopied.look() else null)
    }

    private val barListener = object : BarListener {
        override fun onWord(word: String) = typist.choose(word)
        override fun onForget(word: String) = typist.forget(word)
        override fun onTool(tool: Tool) = use(tool)
        override fun onPasteCopied() {
            val connection = currentInputConnection ?: return
            val info = currentInputEditorInfo ?: return
            typist.stop()
            scope.launch {
                when (justCopied.paste(connection, info)) {
                    Pasted.DONE -> Unit
                    Pasted.NOT_HERE -> say(getString(R.string.picture_on_clipboard))
                    Pasted.FAILED -> say(getString(R.string.copied_gone))
                }
                showCopied()
            }
        }
    }

    private fun use(tool: Tool) {
        val store = app.keyboardSettings
        when (tool) {
            Tool.CLIPS -> openPanel(Panel.CLIPS)
            Tool.EMOJI -> openPanel(Panel.EMOJI)
            Tool.STICKERS -> openPanel(Panel.STICKERS)
            Tool.EDIT -> toggle(Page.EDIT)
            Tool.NUMBERS -> toggle(Page.NUMBERS)
            Tool.VOICE -> if (!voice.start(this)) say(getString(R.string.no_voice))
            Tool.ONE_HAND -> store.change {
                copy(shape = if (shape == Shape.LEFT || shape == Shape.RIGHT) Shape.FULL else Shape.RIGHT)
            }
            Tool.FLOAT -> store.change { copy(shape = if (shape == Shape.FLOATING) Shape.FULL else Shape.FLOATING) }
            Tool.UNDO -> commands.edit(EditKey.UNDO)
            Tool.REDO -> commands.edit(EditKey.REDO)
            Tool.SELECT_ALL -> commands.edit(EditKey.SELECT_ALL)
            Tool.COPY -> commands.edit(EditKey.COPY)
            Tool.PASTE -> commands.edit(EditKey.PASTE)
            Tool.PRIVATE -> store.change { copy(private = !private) }
            Tool.LANGUAGE -> nextLanguage()
            Tool.SETTINGS -> {
                requestHideSelf(0)
                startActivity(keyboardSettingsIntent(this))
            }
        }
    }

    private fun toggle(page: Page) {
        val keys = shown?.keys ?: return
        keys.cancel()
        if (keys.page == page) keys.showFirst() else keys.show(page)
    }

    private fun nextLanguage() {
        val all = settings.languages
        if (all.size < 2) return more.chooseKeyboard()
        more.use(all[(all.indexOf(languageNow()) + 1) % all.size])
    }

    private val more = object : KeyCommands.More {
        override fun openEmoji() = openPanel(Panel.EMOJI)

        override fun use(language: Language) {
            app.keyboardSettings.change { copy(language = language) }
            typist.stop()
            showKeys()
            startTyping()
        }

        override fun chooseKeyboard() = getSystemService(InputMethodManager::class.java).showInputMethodPicker()

        override fun mayCopy(): Boolean {
            if (field.isPassword) say(getString(R.string.no_password_copy))
            return !field.isPassword
        }
    }

    // The panels

    private fun openPanel(panel: Panel) {
        val now = shown ?: return
        if (panel == Panel.CLIPS && isLocked()) return say(getString(R.string.unlock_first))
        now.keys.cancel()
        typist.stop()
        panels.open(panel, now.colors, field.private, isLocked())
    }

    private fun panels() = Panels(this, app, panelOwner, scope, typist, object : Panels.Host {
        override val connection get() = currentInputConnection
        override val editorInfo get() = currentInputEditorInfo
        override fun say(text: String) = this@KeyboardService.say(text)
        override fun show(view: View?, searching: Boolean) {
            val now = shown ?: return
            now.frame.showPanel(view, searching)
            if (searching || view == null) showKeys()
            if (view == null) {
                // With the rules of the field that is there now, which may be another one.
                startTyping()
                // It may have been deleted there.
                showCopied()
            }
        }
    })

    private fun say(text: String) = Toast.makeText(this, text, Toast.LENGTH_SHORT).show()

    companion object {
        private val _isRunning = MutableStateFlow(false)
        /** Android runs this service only while it is the chosen keyboard. */
        val isRunning = _isRunning.asStateFlow()

        private val SEARCH = Field(enter = Enter.SEARCH, suggests = false, corrects = false, learns = false)
    }
}

/** The languages whose words are suggested. */
private fun KeyboardSettings.wordLanguages(): List<Language> {
    val now = language?.takeIf { it in languages } ?: languages.first()
    // Its own words come first.
    return if (mixLanguages) (listOf(now) + languages).distinct() else listOf(now)
}
