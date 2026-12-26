package app.clippond.send

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.Intent.FLAG_ACTIVITY_MULTIPLE_TASK
import android.content.Intent.FLAG_ACTIVITY_NEW_TASK
import android.os.Bundle
import app.clippond.app

/**
 * Sends what is on the clipboard. Android shows that to an app only while one of
 * its windows has the focus. This one gets it, and can't be seen.
 */
class SendClipboardActivity : Activity() {
    private var sent = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Android made it again, for example because the phone was turned.
        sent = savedInstanceState?.getBoolean(SENT) == true
        if (sent) finish()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(SENT, sent)
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        // The focus can come more than once, and one tap sends once.
        if (hasFocus && !sent) {
            sent = true
            sendByHand(app.clipboard::read)
        }
    }

    companion object {
        private const val SENT = "sent"

        /** Opens a new one for each tap, even if the last is not done yet. */
        fun intent(context: Context): Intent = Intent(context, SendClipboardActivity::class.java)
            .addFlags(FLAG_ACTIVITY_NEW_TASK or FLAG_ACTIVITY_MULTIPLE_TASK)
    }
}
