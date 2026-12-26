package app.clippond.clipboard

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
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

/** Android's clipboard. Anyone may write to it, but only the app in front may read. */
class PhoneClipboard(private val context: Context) : SystemClipboard {
    private val manager = context.getSystemService(ClipboardManager::class.java)
    private val notes = context.getSharedPreferences("clipboard", Context.MODE_PRIVATE)

    /** Images from other devices, as the app that pastes one reads it from here. */
    val images: File = context.cacheDir.resolve("images")

    override fun write(clip: ClipContent, id: String) {
        try {
            manager.setPrimaryClip(clip.toClipData(id))
        } catch (_: RuntimeException) {
            // Too large for Android, for example.
            throw ClipboardException.Refused()
        }
        notes.edit {
            putString(MARKER, id)
            putInt(BOOT, bootCount())
        }
    }

    /** Nobody is left whose images these are. */
    fun forgetImages() = images.listFiles().orEmpty().forEach(File::delete)

    /** What is there now, or null if it is empty or we may not look. */
    fun read(): Copied? = manager.primaryClip?.toCopied(context)

    /** The clip we wrote last. A restart of the phone empties the clipboard. */
    fun lastMarker(): String? =
        notes.getString(MARKER, null)?.takeIf { notes.getInt(BOOT, -1) == bootCount() }

    private fun bootCount() = Settings.Global.getInt(context.contentResolver, Settings.Global.BOOT_COUNT, 0)

    private fun ClipContent.toClipData(id: String): ClipData {
        val label = context.getString(R.string.app_name)
        val (text, html, image) = Triple(text, html, image)
        val data = when {
            image != null -> {
                val uri = FileProvider.getUriForFile(context, "${context.packageName}.images", File(image))
                ClipData(label, arrayOf("image/png"), ClipData.Item(uri))
            }
            html != null -> {
                val plain = text ?: HtmlCompat.fromHtml(html, HtmlCompat.FROM_HTML_MODE_COMPACT).toString()
                ClipData.newHtmlText(label, plain, html)
            }
            else -> ClipData.newPlainText(label, text)
        }
        data.description.extras = PersistableBundle().apply { putString(EXTRA_ID, id) }
        return data
    }

    companion object {
        /** Our name for the clip, so that we know it again. */
        const val EXTRA_ID = "app.clippond.id"
        private const val MARKER = "marker"
        private const val BOOT = "boot"

        fun isSensitive(d: ClipDescription) =
            d.extras?.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE) == true
    }
}
