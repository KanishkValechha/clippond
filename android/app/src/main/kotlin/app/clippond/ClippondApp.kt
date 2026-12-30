package app.clippond

import android.app.Application
import android.content.Context
import app.clippond.clipboard.ImageFiles
import app.clippond.clipboard.PhoneClipboard
import app.clippond.keyboard.KeyboardService
import app.clippond.keyboard.clips.ClipHistory
import app.clippond.keyboard.clips.CopyWatcher
import app.clippond.keyboard.clips.unlocked
import app.clippond.keyboard.emoji.EmojiFinder
import app.clippond.keyboard.emoji.EmojiHistory
import app.clippond.keyboard.settings.SettingsStore
import app.clippond.keyboard.setup.KeyboardSetup
import app.clippond.keyboard.words.LearnedWords
import app.clippond.sync.SyncEngine
import app.clippond.update.Updater
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/** Holds what lives as long as the process. */
class ClippondApp : Application() {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    val clipboard by lazy { PhoneClipboard(this) }
    val engine by lazy { SyncEngine(this, clipboard, scope) }
    val updater by lazy { Updater(this, engine, scope) }
    val keyboardSettings by lazy { SettingsStore(this) }
    val keyboardSetup by lazy { KeyboardSetup(this, KeyboardService.isRunning, keyboardSettings, scope) }
    val clipHistory by lazy { ClipHistory(this, { keyboardSettings.now.value.keepFor }) }
    /** One for all times that the keyboard runs, so that a slow picture from before can't overtake a newer copy. */
    val copyWatcher by lazy {
        val settings = keyboardSettings
        CopyWatcher(
            this, clipboard, clipHistory, settings.now, { settings.timesSendingStopped }, engine.state, scope,
        ) { copied, stillWanted ->
            val engine = engine.running()
            if (stillWanted()) engine.copied(copied)
        }
    }
    val learnedWords by lazy { LearnedWords(noBackupFilesDir.resolve("words")) }
    val emoji by lazy { EmojiFinder(this) }
    val emojiHistory by lazy { EmojiHistory(this) }

    override fun onCreate() {
        super.onCreate()
        val now = System.currentTimeMillis()
        scope.launch(Dispatchers.IO) {
            // The keyboard starts us before that, to type the password.
            unlocked().first { it }
            engine.start()
            updater.start()
            ImageFiles(this@ClippondApp).deleteOlderThan(now)
        }
    }
}

val Context.app: ClippondApp
    get() = applicationContext as ClippondApp
