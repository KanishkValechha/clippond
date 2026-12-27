package app.clippond.keyboard.settings

import android.app.Activity
import android.os.Bundle

/** Android's list of keyboards can only open an activity by its name, and this one opens the right page. */
class OpenSettingsActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        startActivity(keyboardSettingsIntent(this))
        finish()
    }
}
