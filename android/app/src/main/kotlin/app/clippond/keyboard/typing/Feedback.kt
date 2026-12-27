package app.clippond.keyboard.typing

import android.content.Context
import android.media.AudioManager
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.view.HapticFeedbackConstants
import android.view.View
import app.clippond.keyboard.keys.Does
import app.clippond.keyboard.settings.KeyboardSettings

/** What a key feels and sounds like. */
class Feedback(context: Context, private val settings: KeyboardSettings) {
    private val audio = context.getSystemService(AudioManager::class.java)
    private val vibrator: Vibrator = context.getSystemService(VibratorManager::class.java).defaultVibrator

    fun key(view: View, does: Does) {
        vibrate(view, HapticFeedbackConstants.KEYBOARD_TAP)
        if (!settings.sound) return
        val sound = when (does) {
            Does.Space -> AudioManager.FX_KEYPRESS_SPACEBAR
            Does.Delete -> AudioManager.FX_KEYPRESS_DELETE
            Does.Enter -> AudioManager.FX_KEYPRESS_RETURN
            else -> AudioManager.FX_KEYPRESS_STANDARD
        }
        audio.playSoundEffect(sound, settings.soundVolume / 100f)
    }

    fun longPress(view: View) = vibrate(view, HapticFeedbackConstants.LONG_PRESS)

    /** Each step of the cursor or of a slide on delete. */
    fun step(view: View) = vibrate(view, HapticFeedbackConstants.CLOCK_TICK)

    private fun vibrate(view: View, kind: Int) {
        if (!settings.vibration) return
        val strength = settings.vibrationStrength
        if (strength == 0) {
            view.performHapticFeedback(kind)
        } else {
            vibrator.vibrate(VibrationEffect.createOneShot(TAP_MS, (strength * 255 / 100).coerceIn(1, 255)))
        }
    }

    private companion object {
        const val TAP_MS = 14L
    }
}
