package app.clippond.keyboard.stickers

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickMultipleVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.IntentCompat
import androidx.lifecycle.lifecycleScope
import app.clippond.R
import app.clippond.ui.ClippondTheme
import java.io.File
import java.io.IOException
import java.io.InputStream
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Adds stickers for the keyboard, which can't ask for pictures itself, and from the
 * share sheet. It can't be seen until there is one still picture to edit.
 */
class AddStickersActivity : ComponentActivity() {
    private val store by lazy { StickerStore.of(this) }
    private var cut by mutableStateOf<Cut?>(null)
    private var saving by mutableStateOf(false)
    private val gifs get() = intent.getBooleanExtra(GIFS, false)

    /** Whether the picker is done. */
    private var answered = false

    private val picker = registerForActivityResult(PickMultipleVisualMedia(MOST_AT_ONCE)) { chosen ->
        answered = true
        if (chosen.isEmpty()) finish() else take(chosen.map { { openPicture(it) } })
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            cut?.let { cut -> ClippondTheme { StickerEditor(cut, saving, ::finish) { save(cut) } } }
        }
        // Another app can reach only the entry in the share sheet, and must not name a file of ours.
        val shared = intent.component?.className != javaClass.name
        val file = if (shared) null else intent.getStringExtra(FILE)?.let(::File)
        when {
            file != null -> take(listOf(file::inputStream))
            shared -> sharedPictures().let { if (it.isEmpty()) finish() else take(it.map { { openPicture(it) } }) }
            // Android made it again. The picker still answers, but only once.
            savedInstanceState != null -> if (savedInstanceState.getBoolean(ANSWERED)) finish()
            else -> picker.launch(
                PickVisualMediaRequest(if (gifs) PickVisualMedia.SingleMimeType("image/gif") else PickVisualMedia.ImageOnly),
            )
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(ANSWERED, answered)
    }

    private fun sharedPictures(): List<Uri> = when (intent.action) {
        Intent.ACTION_SEND -> listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
        Intent.ACTION_SEND_MULTIPLE ->
            IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
        else -> emptyList()
    }.filter { it.scheme == "content" }.take(MOST_AT_ONCE)

    /** One still picture is edited first. Several, and moving ones, are added as they are. */
    private fun take(sources: List<() -> InputStream>) {
        lifecycleScope.launch {
            if (sources.size > 1) return@launch finishWith(sources.map { store.add(it) })
            cut = withContext(Dispatchers.IO) { toEdit(sources.single()) }
            if (cut == null) finishWith(listOf(store.add(sources.single())))
        }
    }

    /** Null if it moves, or can't be read. Then adding it says why. */
    private fun toEdit(open: () -> InputStream): Cut? = try {
        val picture = StickerFiles(cacheDir, cacheDir).copy(open())
        try {
            if (movingKind(picture) == null) Cut(decodeStill(picture, EDITED_SIDE)) else null
        } finally {
            picture.delete()
        }
    } catch (_: IOException) {
        null
    }

    private fun save(cut: Cut) {
        saving = true
        lifecycleScope.launch {
            val sticker = withContext(Dispatchers.Default) { cut.make() }
            if (sticker != null) return@launch finishWith(listOf(store.add(sticker)))
            // The outline has nothing of the picture in it.
            cut.outline = emptyList()
            saving = false
        }
    }

    private fun finishWith(results: List<Added>) {
        val added = results.count { it == Added.YES }
        // What went wrong matters more than what went well.
        val message = when (results.firstOrNull { it != Added.YES }) {
            Added.NO_PICTURE -> getString(R.string.sticker_not_picture)
            Added.TOO_LARGE -> getString(R.string.sticker_too_large)
            Added.NO_ROOM -> getString(R.string.sticker_no_room)
            else -> resources.getQuantityString(
                if (gifs) R.plurals.sticker_gif_added else R.plurals.sticker_added, added, added,
            )
        }
        Toast.makeText(applicationContext, message, Toast.LENGTH_LONG).show()
        finish()
    }

    companion object {
        private const val ANSWERED = "answered"
        private const val GIFS = "gifs"
        private const val FILE = "file"
        private const val MOST_AT_ONCE = 30

        /** Enough to zoom in without seeing it. */
        private const val EDITED_SIDE = 1536

        /** Lets the user choose pictures on this phone. */
        fun choose(context: Context, gifs: Boolean) = open(context).putExtra(GIFS, gifs)

        /** Edits a picture of ours, such as one from the clipboard history. The file stays as it is. */
        fun edit(context: Context, picture: File) = open(context).putExtra(FILE, picture.path)

        private fun open(context: Context) =
            Intent(context, AddStickersActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }
}
