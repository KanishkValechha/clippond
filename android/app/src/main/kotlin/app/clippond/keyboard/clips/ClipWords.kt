package app.clippond.keyboard.clips

import android.content.res.Resources
import app.clippond.R
import app.clippond.sync.SyncState
import app.clippond.ui.Words
import app.clippond.ui.connected

/** Where a copy made now would go. Says "Sends to" only of devices that are connected and not paused. */
internal fun Resources.syncLine(sync: SyncState, sendsCopies: Boolean): String {
    val words = Words(this)
    val view = when (sync) {
        SyncState.Starting -> return getString(R.string.starting)
        is SyncState.Broken -> return words.broken(sync.damagedKey)
        is SyncState.Running -> sync.view
    }
    val syncing = view.connected().filterNot { it.paused }
    return when {
        view.paused || syncing.isEmpty() -> words.summary(view)
        !sendsCopies -> getString(R.string.clips_not_sent)
        syncing.size == 1 -> getString(R.string.clips_send_to, Words.quoted(syncing[0].name))
        else -> getQuantityString(R.plurals.clips_send_to_many, syncing.size, syncing.size)
    }
}

/** How long ago, in as few letters as possible. */
internal fun Resources.shortAge(thenMs: Long, nowMs: Long): String {
    val minutes = ((nowMs - thenMs) / 60_000).coerceAtLeast(0).toInt()
    return when {
        minutes < 1 -> getString(R.string.clips_now)
        minutes < 60 -> getString(R.string.clips_minutes, minutes)
        minutes < 60 * 24 -> getString(R.string.clips_hours, minutes / 60)
        else -> getString(R.string.clips_days, minutes / (60 * 24))
    }
}
