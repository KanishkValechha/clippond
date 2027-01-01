package app.clippond.keyboard.settings

import app.clippond.ClippondApp
import app.clippond.keyboard.KeyboardPreview
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Connects the pages to the parts of the app. */
fun keyboardPageActions(app: ClippondApp, open: (KeyboardPage) -> Unit, setUp: () -> Unit): PageActions {
    val store = app.keyboardSettings
    val photo = KeyboardPhoto(app)
    return PageActions(
        change = store::change,
        reset = store::reset,
        open = open,
        setUp = setUp,
        takePhoto = { picked ->
            photo.take(picked).also { taken ->
                if (taken) store.change { copy(photo = true, photoNumber = photoNumber + 1) }
            }
        },
        removePhoto = {
            store.change { copy(photo = false) }
            photo.remove()
        },
        eraseClips = { app.scope.launch { app.clipHistory.eraseAll() } },
        learnedWords = { withContext(Dispatchers.IO) { app.learnedWords.all() } },
        forget = { app.learnedWords.forget(it) },
        forgetAll = {
            app.learnedWords.eraseAll()
            app.emojiHistory.forget()
        },
        preview = { settings, onTap -> KeyboardPreview(settings, onTap = onTap) },
    )
}
