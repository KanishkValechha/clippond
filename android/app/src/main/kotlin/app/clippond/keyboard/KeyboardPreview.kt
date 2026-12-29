package app.clippond.keyboard

import android.annotation.SuppressLint
import android.content.Context
import android.view.MotionEvent
import android.view.View
import android.widget.FrameLayout
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.viewinterop.AndroidView
import app.clippond.keyboard.bar.Bar
import app.clippond.keyboard.bar.BarListener
import app.clippond.keyboard.keys.AboveKeys
import app.clippond.keyboard.keys.EditKey
import app.clippond.keyboard.keys.KeyPad
import app.clippond.keyboard.keys.KeyTarget
import app.clippond.keyboard.keys.Language
import app.clippond.keyboard.look.colorsFor
import app.clippond.keyboard.settings.KeyboardPhoto
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.keyboard.settings.Shape
import app.clippond.keyboard.settings.Tool
import app.clippond.keyboard.typing.Field

/** The real keyboard with these settings, to look at. */
@Composable
fun KeyboardPreview(settings: KeyboardSettings, modifier: Modifier = Modifier) {
    key(settings, LocalConfiguration.current) {
        AndroidView({ Preview(it, settings) }, modifier.fillMaxWidth().clearAndSetSemantics {})
    }
}

/** It lets no touch through to the keys. */
@SuppressLint("ViewConstructor")
private class Preview(context: Context, settings: KeyboardSettings) : FrameLayout(context) {
    init {
        val colors = colorsFor(context, settings)
        val keys = KeyPad(context, settings, colors, AboveKeys(context, colors, settings.textSize / 100f), Nobody)
        val photo = KeyboardPhoto(context).file.takeIf { settings.photo && it.exists() }
        // A floating one needs the whole screen.
        val fits = if (settings.shape == Shape.FLOATING) settings.copy(shape = Shape.FULL) else settings
        addView(KeyboardFrame(context, fits, colors, keys, Bar(context, colors, settings.tools, Nobody), photo, FloatingPlace()) {})
        keys.start(Field(), settings.language ?: settings.languages.first())
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
    }

    override fun onInterceptTouchEvent(event: MotionEvent) = true
}

internal object Nobody : KeyTarget, BarListener {
    override fun type(text: String, x: Float, y: Float) = Unit
    override fun space() = Unit
    override fun enter() = Unit
    override fun delete(wholeWord: Boolean) = true
    override fun selectWords(count: Int) = Unit
    override fun deleteSelection() = Unit
    override fun moveCursor(steps: Int) = true
    override fun cursorDone() = Unit
    override fun pressShift() = Unit
    override fun releaseShift() = Unit
    override fun swipe(path: FloatArray) = Unit
    override fun edit(how: EditKey) = Unit
    override fun openEmoji() = Unit
    override fun use(language: Language) = Unit
    override fun chooseKeyboard() = Unit
    override val selecting = false
    override fun onWord(word: String) = Unit
    override fun onForget(word: String) = Unit
    override fun onTool(tool: Tool) = Unit
    override fun onPasteCopied() = Unit
}
