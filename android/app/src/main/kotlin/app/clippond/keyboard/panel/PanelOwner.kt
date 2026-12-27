package app.clippond.keyboard.panel

import android.content.Context
import android.view.View
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.ComposeView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import androidx.lifecycle.setViewTreeLifecycleOwner
import androidx.savedstate.SavedStateRegistryController
import androidx.savedstate.SavedStateRegistryOwner
import androidx.savedstate.setViewTreeSavedStateRegistryOwner

/** Gives Compose in the keyboard's window what an activity would give it. */
class PanelOwner : LifecycleOwner, SavedStateRegistryOwner {
    private val registry = LifecycleRegistry(this)
    private val saved = SavedStateRegistryController.create(this).apply { performRestore(null) }
    override val lifecycle: Lifecycle get() = registry
    override val savedStateRegistry get() = saved.savedStateRegistry

    init {
        registry.currentState = Lifecycle.State.CREATED
    }

    /** While the keyboard can't be seen, nothing in a panel moves or draws. */
    fun setVisible(visible: Boolean) {
        registry.currentState = if (visible) Lifecycle.State.RESUMED else Lifecycle.State.CREATED
    }

    fun destroy() {
        registry.currentState = Lifecycle.State.DESTROYED
    }

    fun attachTo(window: View) {
        window.setViewTreeLifecycleOwner(this)
        window.setViewTreeSavedStateRegistryOwner(this)
    }

    fun view(context: Context, content: @Composable () -> Unit) = ComposeView(context).apply { setContent(content) }
}
