package app.clippond.send

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.core.content.IntentCompat
import app.clippond.clipboard.copiedImage
import app.clippond.clipboard.copiedText
import app.clippond.rust.Copied

/** The share sheet and the text selection menu. It shows nothing of its own. */
class ShareActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Android made it again, and it was sent the first time.
        if (savedInstanceState != null) return finish()
        val shared = intent
        sendByHand { content(shared) }
    }

    private fun content(intent: Intent): Copied? = when (intent.action) {
        Intent.ACTION_PROCESS_TEXT ->
            intent.getCharSequenceExtra(Intent.EXTRA_PROCESS_TEXT)?.toString()?.let { copiedText(it) }
        Intent.ACTION_SEND -> shared(intent)
        else -> null
    }

    private fun shared(intent: Intent): Copied? {
        val stream = IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)
        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
        return when {
            stream != null -> copiedImage(this, stream)
            !text.isNullOrEmpty() -> copiedText(text, intent.getStringExtra(Intent.EXTRA_HTML_TEXT))
            else -> null
        }
    }
}
