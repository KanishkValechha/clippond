package app.clippond.clipboard

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.os.PersistableBundle
import android.provider.Settings
import androidx.core.content.FileProvider
import androidx.core.content.edit
import androidx.core.text.HtmlCompat
import app.clippond.R
import app.clippond.rust.ClipContent
import app.clippond.rust.ClipboardException
import app.clippond.rust.Copied
import app.clippond.rust.SystemClipboard
import java.io.File

class Picture(val file: File, val mime: String)

/** For other apps, which may read it only if they are allowed to. */
fun Context.uriOf(file: File): Uri = FileProvider.getUriForFile(this, "$packageName.images", file)

/** Android's clipboard. Anyone may write to it, but only the app in front and the keyboard may read. */
class PhoneClipboard(private val context: Context) : SystemClipboard {
    private val manager = context.getSystemService(ClipboardManager::class.java)
    // Closed until the phone is first unlocked, and the keyboard is there before that.
    private val notes by lazy { context.getSharedPreferences("clipboard", Context.MODE_PRIVATE) }

    /** Images from other devices, as the app that pastes one reads it from here. */
    val images: File by lazy { context.cacheDir.resolve("images") }

    /** Hears of each clip from another device and its id, once it is on the clipboard. Must be quick. */
    @Volatile var onWritten: ((ClipContent, String) -> Unit)? = null

    override fun write(clip: ClipContent, id: String) {
        val image = clip.image?.let { Picture(File(it), "image/png") }
        if (!put(clip.text, clip.html, image) { putString(EXTRA_ID, id) }) throw ClipboardException.Refused()
        notes.edit {
            putString(MARKER, id)
            putInt(BOOT, bootCount())
        }
        onWritten?.invoke(clip, id)
    }

    /**
     * Puts this on the clipboard, as if it was copied just now. False if Android refuses,
     * because it is too large for example. The picture must be in a folder of `images.xml`.
     * One that isn't new is only there for the user to paste by hand, and goes nowhere else.
     */
    fun put(text: String?, html: String? = null, picture: Picture? = null, isNew: Boolean = true): Boolean =
        put(text, html, picture) { if (!isNew) putBoolean(EXTRA_STAYS, true) }

    private fun put(text: String?, html: String?, picture: Picture?, extras: PersistableBundle.() -> Unit): Boolean = try {
        manager.setPrimaryClip(clipData(text, html, picture).apply { description.extras = PersistableBundle().apply(extras) })
        true
    } catch (_: RuntimeException) {
        false
    }

    /** Nobody is left whose images these are. */
    fun forgetImages() = images.listFiles().orEmpty().forEach(File::delete)

    /** What is there now, or null if it is empty or we may not look. */
    fun read(): Copied? = manager.primaryClip?.toCopied(context)

    /** The clip we wrote last. A restart of the phone empties the clipboard. */
    fun lastMarker(): String? =
        notes.getString(MARKER, null)?.takeIf { notes.getInt(BOOT, -1) == bootCount() }

    private fun bootCount() = Settings.Global.getInt(context.contentResolver, Settings.Global.BOOT_COUNT, 0)

    private fun clipData(text: String?, html: String?, picture: Picture?): ClipData {
        val label = context.getString(R.string.app_name)
        return when {
            picture != null -> {
                val item = ClipData.Item(context.uriOf(picture.file))
                ClipData(label, arrayOf(picture.mime), item)
            }
            html != null -> {
                val plain = text ?: HtmlCompat.fromHtml(html, HtmlCompat.FROM_HTML_MODE_COMPACT).toString()
                ClipData.newHtmlText(label, plain, html)
            }
            else -> ClipData.newPlainText(label, text)
        }
    }

    companion object {
        /** Our name for the clip, so that we know it again. */
        const val EXTRA_ID = "app.clippond.id"
        private const val EXTRA_STAYS = "app.clippond.stays"
        private const val MARKER = "marker"
        private const val BOOT = "boot"

        /** We put it there for pasting only. */
        fun stays(d: ClipDescription) = d.extras?.getBoolean(EXTRA_STAYS) == true

        fun isSensitive(d: ClipDescription) =
            d.extras?.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE) == true
    }
}
