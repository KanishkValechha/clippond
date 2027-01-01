package app.clippond.keyboard.themes

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.toMutableStateList
import app.clippond.keyboard.settings.OwnTheme
import kotlinx.coroutines.delay
import kotlinx.serialization.json.Json

/**
 * The theme while it is being changed. A finger on a slider changes it many times a
 * second, and only where it rests is saved and can be gone back to.
 */
class Draft private constructor(now: OwnTheme, before: List<OwnTheme>) {
    constructor(saved: OwnTheme) : this(saved, listOf(saved))

    var theme by mutableStateOf(now)
        private set
    private val rested = before.toMutableStateList()
    val canUndo get() = rested.size > 1 || theme != rested.last()

    fun change(how: OwnTheme.() -> OwnTheme) {
        theme = theme.how()
    }

    fun undo() {
        if (theme == rested.last() && rested.size > 1) rested.removeAt(rested.lastIndex)
        theme = rested.last()
    }

    fun rest() {
        if (theme != rested.last()) rested += theme
        if (rested.size > MOST) rested.removeAt(0)
    }

    companion object {
        private const val MOST = 50
        /** Android keeps little for a page that it makes anew, as it does when the phone turns or night falls. */
        private const val KEPT = 10

        val Saver = listSaver<Draft, String>(
            save = { draft -> (draft.rested.takeLast(KEPT) + draft.theme).map { Json.encodeToString(it) } },
            restore = { all ->
                val themes = all.map { Json.decodeFromString<OwnTheme>(it) }
                Draft(themes.last(), themes.dropLast(1))
            },
        )
    }
}

@Composable
fun rememberDraft(saved: OwnTheme, onSave: (OwnTheme) -> Unit): Draft {
    val draft = rememberSaveable(saved.number, saver = Draft.Saver) { Draft(saved) }
    val save by rememberUpdatedState(onSave)
    LaunchedEffect(draft.theme) {
        delay(REST_MS)
        draft.rest()
        save(draft.theme)
    }
    DisposableEffect(draft) { onDispose { save(draft.theme) } }
    return draft
}

private const val REST_MS = 300L
