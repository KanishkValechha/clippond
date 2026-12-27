package app.clippond.keyboard.clips

import androidx.compose.runtime.Immutable

/** Everything the panel shows. */
@Immutable
data class ClipsState(
    val unlocked: Boolean = true,
    /** Whether new clips are kept, and whether private mode is why they aren't. */
    val keeps: Boolean = true,
    val private: Boolean = false,
    /** Null until they were read. */
    val clips: List<SavedClip>? = null,
    val hasMore: Boolean = false,
    val filter: Filter = Filter.ALL,
    val pinned: Int = 0,
    /** What was just deleted and can still come back. */
    val deleted: List<Long> = emptyList(),
    /** One line about the other devices. */
    val sync: String = "",
)

class ClipsActions(
    val paste: (SavedClip) -> Unit,
    /** Onto the clipboard. */
    val copy: (SavedClip) -> Unit,
    val share: (SavedClip) -> Unit,
    val makeSticker: (SavedClip) -> Unit,
    /** Or unpins it. */
    val pin: (SavedClip) -> Unit,
    val delete: (SavedClip) -> Unit,
    val undo: () -> Unit,
    /** It is too late to undo. */
    val forgetDeleted: () -> Unit,
    val clear: (keepPinned: Boolean) -> Unit,
    val filter: (Filter) -> Unit,
    val more: () -> Unit,
    val turnOn: () -> Unit,
)
