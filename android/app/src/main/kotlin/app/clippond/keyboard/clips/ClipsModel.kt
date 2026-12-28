package app.clippond.keyboard.clips

import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import app.clippond.R
import app.clippond.clipboard.Picture
import app.clippond.clipboard.PhoneClipboard
import app.clippond.clipboard.uriOf
import app.clippond.keyboard.panel.PanelSearch
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.sync.SyncState
import java.io.IOException
import kotlin.math.max
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What the panel needs from the keyboard around it. */
interface ClipsHost {
    val connection: InputConnection?
    val editorInfo: EditorInfo?
    /** Shows a short sentence for a moment. */
    fun say(text: String)
    fun makeSticker(picture: Picture)
    fun turnOnHistory()
}

/** Keeps the panel's state, and does what is tapped there. Used on the main thread. */
class ClipsModel(
    private val context: Context,
    private val history: ClipHistory,
    private val clipboard: PhoneClipboard,
    private val settings: StateFlow<KeyboardSettings>,
    private val sync: StateFlow<SyncState>,
    /** On the main thread. */
    private val scope: CoroutineScope,
    private val host: ClipsHost,
) {
    var state by mutableStateOf(ClipsState())
        private set

    private data class Wanted(val filter: Filter = Filter.ALL, val search: String = "", val count: Int = PAGE)

    private val wanted = MutableStateFlow(Wanted())

    val actions = ClipsActions(
        paste = { clip -> scope.launch { paste(clip) } },
        copy = { clip -> scope.launch { if (copy(clip)) host.say(context.getString(R.string.clips_copied)) } },
        share = { clip -> scope.launch { share(clip) } },
        makeSticker = { clip -> clip.image?.let { host.makeSticker(it.picture) } },
        pin = { clip -> scope.launch { history.pin(clip.id, !clip.pinned) } },
        delete = { clip ->
            state = state.copy(clips = state.clips?.minus(clip), deleted = state.deleted + clip.id)
            scope.launch { history.delete(clip) }
        },
        undo = {
            val ids = state.deleted
            state = state.copy(deleted = emptyList())
            scope.launch { history.restore(ids) }
        },
        forgetDeleted = ::forgetDeleted,
        clear = { keepPinned ->
            // What was deleted before that goes for good as well, and there is nothing left to undo.
            forgetDeleted()
            scope.launch { history.clear(keepPinned) }
        },
        filter = { filter -> wanted.update { Wanted(filter, it.search) } },
        // By half as many again, so that the end of a long history isn't read over and over.
        more = { wanted.update { it.copy(count = it.count + max(PAGE, it.count / 2)) } },
        turnOn = {
            host.turnOnHistory()
            // Only a line goes away in the panel, and TalkBack tells nobody of that.
            val private = settings.value.private
            host.say(context.getString(if (private) R.string.clips_private else R.string.clips_turned_on))
        },
    )

    /** Keeps the state right for as long as the panel is there. */
    suspend fun follow(search: PanelSearch): Unit = coroutineScope {
        wanted.value = Wanted()
        launch { history.expire() }
        launch {
            combine(context.mayShowClips(), settings, sync) { unlocked, settings, sync ->
                state = state.copy(
                    unlocked = unlocked,
                    keeps = settings.keepClips,
                    private = settings.private,
                    sync = context.resources.syncLine(sync, settings.sendCopies),
                )
            }.collect {}
        }
        launch { snapshotFlow { search.text }.collect { text -> wanted.update { Wanted(it.filter, text) } } }
        try {
            combine(wanted, history.changes, context.mayShowClips()) { wanted, _, _ -> wanted }.collectLatest(::read)
        } finally {
            if (state.deleted.isNotEmpty()) forgetDeleted()
            // They may be erased before the panel opens again.
            state = ClipsState()
            thumbnails.evictAll()
        }
    }

    private suspend fun read(wanted: Wanted) {
        // The filters can't be seen during a search, so it goes through everything.
        val filter = if (wanted.search.isBlank()) wanted.filter else Filter.ALL
        val clips = history.page(filter, wanted.search, 0, wanted.count)
        val pinned = history.countPinned()
        state = state.copy(
            clips = clips,
            hasMore = clips.size == wanted.count,
            filter = wanted.filter,
            pinned = pinned,
        )
    }

    private fun forgetDeleted() {
        state = state.copy(deleted = emptyList())
        scope.launch { history.forgetDeleted() }
    }

    private suspend fun paste(clip: SavedClip) {
        val connection = host.connection
        val field = host.editorInfo
        val image = clip.image
        val done = when {
            connection == null || field == null -> false
            image != null -> insertPicture(context, connection, field, image.file, image.mime)
            else -> history.text(clip.id)?.let { insertText(connection, it.text) } ?: return
        }
        if (done) return history.pasted(clip.id)
        val why = if (image != null && connection != null) R.string.clips_no_pictures else R.string.clips_no_field
        if (copy(clip, isNew = false)) host.say(context.getString(why))
    }

    private suspend fun copy(clip: SavedClip, isNew: Boolean = true): Boolean {
        val done = withContext(Dispatchers.IO) {
            if (clip.image != null) {
                val picture = readable(clip.image) ?: return@withContext false
                clipboard.put(text = null, picture = picture, isNew = isNew)
            } else {
                history.text(clip.id)?.let { clipboard.put(it.text, it.html, isNew = isNew) } ?: false
            }
        }
        if (!done) host.say(context.getString(R.string.clips_refused))
        return done
    }

    private suspend fun share(clip: SavedClip) {
        val intent = Intent(Intent.ACTION_SEND)
        val image = clip.image
        if (image != null) {
            val picture = withContext(Dispatchers.IO) { readable(image) } ?: return
            val uri = context.uriOf(picture.file)
            intent.setType(picture.mime).putExtra(Intent.EXTRA_STREAM, uri)
            // The list of apps passes the permission on only for what is in here.
            intent.clipData = ClipData.newRawUri(null, uri)
            intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        } else {
            intent.setType("text/plain").putExtra(Intent.EXTRA_TEXT, history.text(clip.id)?.text ?: return)
        }
        try {
            context.startActivity(Intent.createChooser(intent, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        } catch (_: RuntimeException) {
            host.say(context.getString(R.string.clips_refused))
        }
    }

    private fun readable(image: SavedImage): Picture? = try {
        context.outgoing(image.file, image.mime)
    } catch (_: IOException) {
        null
    }

    private companion object {
        const val PAGE = 60
    }
}
