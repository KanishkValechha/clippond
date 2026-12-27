package app.clippond.keyboard.panel

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * What is typed to search in a panel. The text field of the app keeps the focus, so
 * the keys write here instead. While `active`, the panel is short and the keys are below it.
 */
@Stable
class PanelSearch {
    var text by mutableStateOf("")
    var active by mutableStateOf(false)
        private set

    fun start() {
        text = ""
        active = true
    }

    fun stop() {
        text = ""
        active = false
    }
}
