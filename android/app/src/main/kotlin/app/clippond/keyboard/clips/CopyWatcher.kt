package app.clippond.keyboard.clips

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.util.Log
import androidx.core.content.edit
import app.clippond.clipboard.PhoneClipboard
import app.clippond.clipboard.items
import app.clippond.clipboard.marker
import app.clippond.clipboard.readyToSend
import app.clippond.clipboard.toCopied
import app.clippond.keyboard.settings.KeyboardSettings
import app.clippond.rust.ClipContent
import app.clippond.rust.Copied
import app.clippond.rust.View
import app.clippond.sync.SyncState
import java.io.File
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Notices each copy while the keyboard runs, as Android lets the keyboard read the
 * clipboard at any time. A copy goes into the history and to the other devices.
 * What is marked as sensitive goes nowhere.
 */
class CopyWatcher(
    private val context: Context,
    private val clipboard: PhoneClipboard,
    private val history: ClipHistory,
    private val settings: StateFlow<KeyboardSettings>,
    /** How often sending was turned off. */
    private val timesStopped: () -> Int,
    private val sync: StateFlow<SyncState>,
    private val scope: CoroutineScope,
    /** Hands a copy to the engine once that runs, if it is still wanted by then. */
    private val send: suspend (Copied, stillWanted: () -> Boolean) -> Unit,
) {
    private val manager = context.getSystemService(ClipboardManager::class.java)
    private val notes by lazy { context.getSharedPreferences("clips", Context.MODE_PRIVATE) }
    private var watching: Job? = null

    /** Reads one change at a time, and does nothing slow. */
    private val reading = Dispatchers.IO.limitedParallelism(1)
    private val sending = Dispatchers.IO.limitedParallelism(1)
    private val converting = Mutex()
    /** One copy after the other, as for the engine the last one is the newest. */
    private val handingOver = Mutex()
    /** The last one that was handed over. Only for whoever holds that. */
    private var handedOver = 0

    /** Counts the changes, so that a slow image knows whether something came after it. */
    @Volatile private var newest = 0
    private var last: Pair<Long, Int>? = null
    /** The last copy that Android told of. It may still have to be read. */
    @Volatile private var told: Told? = null

    /** A copy, and what the user wanted then. Reading comes later, and by then they may want something else. */
    private inner class Told(val time: Long, /** It may have been there for long. */ val first: Boolean) {
        val settings = this@CopyWatcher.settings.value
        val erased = history.timesErased
        private val stopped = timesStopped()

        fun maySend() = settings.sendCopies && this@CopyWatcher.settings.value.sendCopies && timesStopped() == stopped
    }

    /** On the main thread, as is `stop`. */
    fun start() {
        val before = watching
        if (before?.isActive == true) return
        watching = scope.launch {
            before?.join()
            context.unlocked().first { it }
            launch { nameDevices() }
            launch { expireInTime() }
            val listener = ClipboardManager.OnPrimaryClipChangedListener { look() }
            clipboard.onWritten = ::written
            // Before listening, so that a copy made in between counts as a new one.
            val there = manager.primaryClipDescription?.timestamp
            manager.addPrimaryClipChangedListener(listener)
            try {
                look(there)
                awaitCancellation()
            } finally {
                manager.removePrimaryClipChangedListener(listener)
                clipboard.onWritten = null
            }
        }
    }

    /** What was copied until now is still taken care of. */
    fun stop() {
        watching?.cancel()
    }

    /** `there` is the time of the clip that was there before we listened. */
    private fun look(there: Long? = null) {
        quietly {
            val time = manager.primaryClipDescription?.timestamp ?: return
            // Android may tell of a copy again, and the first time counts.
            if (told?.time != time) told = Told(time, first = time == there)
        }
        scope.launch(reading) {
            quietly {
                val before = told
                val clip = manager.primaryClip ?: return@launch
                // The next one may have come meanwhile. If this is newer than both, the news of it is on its way.
                val about = listOfNotNull(before, told).find { it.time == clip.description.timestamp }
                if (about != null) noticed(clip, about)
            }
        }
    }

    private fun noticed(clip: ClipData, told: Told) {
        val first = told.first
        val time = clip.description.timestamp
        // Android tells of one text twice: once more when it has looked for links in it.
        val same = time to clip.items().map { it.uri ?: it.text?.toString() }.hashCode()
        if (same == last) return
        last = same
        val turn = ++newest
        val known = first && notes.getLong(SEEN, 0) == time
        notes.edit { putLong(SEEN, time) }
        val marker = clip.marker()
        // It is still on the clipboard, but was erased here.
        if (first && time <= history.removedUntil) return
        if (known || PhoneClipboard.isSensitive(clip.description) || PhoneClipboard.stays(clip.description)) return
        // `written` has seen to it.
        if (marker != null && !first) return

        val now = System.currentTimeMillis()
        val at = if (first && time in 1..now) time else now
        val asked = told.settings
        val erased = told.erased
        val sends = !first && told.maySend()
        val wanted = told::maySend
        if (clip.items().none { it.uri != null }) {
            val copied = clip.toCopied(context) ?: return
            if (asked.keepsClips) keepText(copied.text, copied.html, at, marker, erased)
            if (sends) scope.launch(sending) { quietly { handOver(copied, turn, wanted) } }
        } else {
            // Opened at once, as the next copy ends our permission to read it.
            scope.launch(Dispatchers.IO) {
                quietly { clip.toCopied(context)?.let { takeImage(it, at, turn, asked, wanted.takeIf { sends }, erased) } }
            }
        }
    }

    private suspend fun takeImage(
        copied: Copied,
        at: Long,
        turn: Int,
        asked: KeyboardSettings,
        /** Null if it isn't to be sent at all. */
        wanted: (() -> Boolean)?,
        erased: Int,
    ) {
        val picture = copied.image?.let(::File)
        try {
            when {
                picture != null -> if (asked.keepsClips && asked.keepImages) keepImage(picture, at, copied.marker, erased)
                asked.keepsClips -> keepText(copied.text, copied.html, at, copied.marker, erased)
            }
            if (wanted == null) return
            converting.withLock {
                if (turn != newest) return
                val ready = copied.readyToSend(context)
                try {
                    handOver(ready, turn) { turn == newest && wanted() }
                } finally {
                    ready.image?.let { File(it).delete() }
                }
            }
        } finally {
            picture?.delete()
        }
    }

    /** If the engine can't start, nobody gets it. */
    private suspend fun handOver(copied: Copied, turn: Int, stillWanted: () -> Boolean) = handingOver.withLock {
        // Two threads bring them here, and an older one must not become the newest.
        if (turn < handedOver) return@withLock
        withTimeoutOrNull(10.seconds) {
            send(copied, stillWanted)
            handedOver = turn
        }
    }

    /** The engine put this on the clipboard, for another device. */
    private fun written(clip: ClipContent, id: String) {
        val asked = settings.value
        if (!asked.keepsClips) return
        val at = System.currentTimeMillis()
        val image = clip.image
        val erased = history.timesErased
        when {
            image == null -> keepText(clip.text, clip.html, at, id, erased)
            asked.keepImages -> scope.launch(Dispatchers.IO) { keepImage(File(image), at, id, erased) }
        }
    }

    private fun keepText(text: String?, html: String?, at: Long, marker: String?, erased: Int) {
        if (text == null) return
        scope.launch(Dispatchers.IO) {
            history.addText(text, html, at, marker, erased)
            nameDevice(marker)
        }
    }

    private suspend fun keepImage(file: File, at: Long, marker: String?, erased: Int) {
        quietly { history.addImage(file, at, marker, erased) }
        nameDevice(marker)
    }

    /** The view may have named the device before the clip was in the history, or does so later. */
    private suspend fun nameDevice(marker: String?) {
        val (id, device) = sync.value.lastFromElsewhere() ?: return
        if (id == marker) history.cameFrom(id, device)
    }

    private suspend fun nameDevices() =
        sync.mapNotNull { it.lastFromElsewhere() }.distinctUntilChanged().collect { (id, device) ->
            history.cameFrom(id, device)
        }

    /** Someone who keeps clips for an hour expects them to be gone after it. */
    private suspend fun expireInTime() = settings.map { it.keepFor }.distinctUntilChanged().collectLatest {
        while (true) {
            history.expire()
            delay(10.minutes)
        }
    }

    /** Other apps' pictures fail in many ways, and none of them should end the keyboard. */
    private inline fun quietly(what: () -> Unit) {
        try {
            what()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w("Clippond", "can't take a copy: ${e.javaClass.simpleName}")
        }
    }

    private companion object {
        /** When the clip was copied that we saw last. */
        const val SEEN = "seen"
    }
}

private val KeyboardSettings.keepsClips get() = keepClips && !private

/** The marker of the last clip and the name of its device, if it isn't from this phone. */
private fun SyncState.lastFromElsewhere(): Pair<String, String>? {
    val view: View = (this as? SyncState.Running)?.view ?: return null
    val last = view.last ?: return null
    return view.devices.find { it.id == last.from }?.let { last.id to it.name }
}
