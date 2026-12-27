package app.clippond.keyboard.panel

import android.content.Context
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.clippond.ClippondApp
import app.clippond.R
import app.clippond.clipboard.Picture
import app.clippond.keyboard.clips.ClipsHost
import app.clippond.keyboard.clips.ClipsModel
import app.clippond.keyboard.clips.ClipsPanel
import app.clippond.keyboard.clips.insertPicture
import app.clippond.keyboard.emoji.EmojiActions
import app.clippond.keyboard.emoji.EmojiPage
import app.clippond.keyboard.emoji.EmojiPanel
import app.clippond.keyboard.emoji.LettersKey
import app.clippond.keyboard.emoji.RepeatKey
import app.clippond.keyboard.look.Colors
import app.clippond.keyboard.look.KeyboardTheme
import app.clippond.keyboard.stickers.AddStickersActivity
import app.clippond.keyboard.stickers.Sticker
import app.clippond.keyboard.stickers.StickerActions
import app.clippond.keyboard.stickers.StickerStore
import app.clippond.keyboard.typing.Typist
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

enum class Panel { CLIPS, EMOJI, STICKERS }

/** Opens and closes what takes the place of the keys. */
class Panels(
    private val context: Context,
    private val app: ClippondApp,
    private val owner: PanelOwner,
    private val scope: CoroutineScope,
    private val typist: Typist,
    private val host: Host,
) {
    interface Host {
        val connection: InputConnection?
        val editorInfo: EditorInfo?
        fun say(text: String)
        /** Puts the view in place of the keys, or above them while something is searched. Null shows the keys alone. */
        fun show(view: View?, searching: Boolean)
    }

    val search = PanelSearch()
    var open: Panel? = null
        private set
    /** The field is one where nothing used before may show, or be remembered. */
    private var private = false
    private var searching: Job? = null
    private val settings = app.keyboardSettings

    private val clips by lazy {
        ClipsModel(context, app.clipHistory, app.clipboard, settings.now, app.engine.state, scope, object : ClipsHost {
            override val connection get() = host.connection
            override val editorInfo get() = host.editorInfo
            override fun say(text: String) = host.say(text)
            override fun makeSticker(picture: Picture) = context.startActivity(AddStickersActivity.edit(context, picture.file))
            override fun turnOnHistory() = settings.change { copy(keepClips = true) }
        })
    }

    private val stickers = StickerStore.of(context)
    private val stickerActions = StickerActions(
        insert = ::insert,
        add = { gifs -> context.startActivity(AddStickersActivity.choose(context, gifs)) },
        setFavourite = stickers::setFavourite,
        delete = stickers::delete,
        bringBack = stickers::bringBack,
    )

    private fun insert(sticker: Sticker) {
        val connection = host.connection ?: return
        val field = host.editorInfo ?: return
        // Another field may have the focus by the time it is done.
        val remembers = !private && !settings.now.value.private
        scope.launch {
            if (insertPicture(context, connection, field, sticker.file, sticker.mime)) {
                if (remembers) stickers.used(sticker)
            } else {
                host.say(context.getString(R.string.no_pictures_here))
            }
        }
    }

    private val emojiActions = EmojiActions(type = { typist.insert(it) }, delete = { typist.delete() }, back = ::close)

    /** On a `locked` phone nobody gets to see the stickers, which can be photos. */
    fun open(panel: Panel, colors: Colors, private: Boolean, locked: Boolean) {
        close()
        open = panel
        this.private = private
        if (panel != Panel.CLIPS) {
            scope.launch { app.emojiHistory.load() }
            scope.launch { stickers.load() }
            scope.launch { app.emoji.loadNames(settings.now.value.languages) }
        }
        val view = owner.view(context) {
            KeyboardTheme(colors) { if (panel == Panel.CLIPS) Clips() else Emoji(panel, locked) }
        }
        // The panel starts and ends its search itself.
        searching = scope.launch { snapshotFlow { search.active }.collect { host.show(view, it) } }
    }

    /** With the same keys below it as the emoji have. */
    @Composable
    private fun Clips() = Column {
        ClipsPanel(clips, search, Modifier.weight(1f))
        if (!search.active) {
            Row {
                LettersKey(::close, Modifier.width(72.dp))
                Spacer(Modifier.weight(1f))
                RepeatKey(R.drawable.ic_emoji_delete, stringResource(R.string.emoji_delete), Modifier.width(72.dp)) {
                    typist.delete()
                    // The next clip must not take the place of the word that is left.
                    typist.stop()
                }
            }
        }
    }

    @Composable
    private fun Emoji(panel: Panel, locked: Boolean) {
        val book by app.emoji.book.collectAsState()
        val now by settings.now.collectAsState()
        val all by stickers.all.collectAsState()
        val start = if (panel == Panel.STICKERS) EmojiPage.STICKERS else EmojiPage.EMOJI
        val hides = private || now.private
        val shown = when {
            locked -> emptyList()
            // Their order would tell which were used last.
            hides -> all.sortedWith(compareByDescending(Sticker::favourite).thenBy { it.file.name })
            else -> all
        }
        EmojiPanel(book, app.emojiHistory, shown, search, now, hides, emojiActions, stickerActions, start = start)
    }

    fun close() {
        if (open == null) return
        open = null
        searching?.cancel()
        search.stop()
        host.show(null, searching = false)
    }
}
