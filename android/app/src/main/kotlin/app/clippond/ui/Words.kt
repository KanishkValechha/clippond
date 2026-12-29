package app.clippond.ui

import android.content.res.Resources
import app.clippond.R
import app.clippond.rust.ClipKind
import app.clippond.rust.Delivery
import app.clippond.rust.Device
import app.clippond.rust.DeviceState
import app.clippond.rust.LastClip
import app.clippond.rust.NotSent
import app.clippond.rust.Notice
import app.clippond.rust.NoticeKind
import app.clippond.rust.PairingError
import app.clippond.rust.PathClass
import app.clippond.rust.RefusedBecause
import app.clippond.rust.SendOutcome
import app.clippond.rust.Unreachable
import app.clippond.rust.UpdateFound
import app.clippond.rust.View
import app.clippond.rust.Way
import app.clippond.update.Doing
import app.clippond.update.Trouble

fun View.connected() = devices.filter { it.state == DeviceState.CONNECTED }

/**
 * What the app says. Short, plain, and never more hopeful than the truth. The
 * Mac app says the same in `crates/clippond-desktop/src/words/`.
 */
class Words(private val res: Resources) {
    fun summary(v: View): String {
        val connected = v.connected()
        val syncing = connected.filterNot { it.paused }
        return when {
            v.paused -> say(R.string.summary_paused)
            v.devices.isEmpty() -> say(R.string.summary_no_devices)
            syncing.size == 1 -> say(R.string.summary_connected, quoted(syncing[0].name))
            syncing.size > 1 -> count(R.plurals.summary_connected_many, syncing.size)
            connected.size == 1 -> say(R.string.refused_paused, quoted(connected[0].name))
            connected.size > 1 -> say(R.string.summary_all_paused)
            v.devices.size == 1 -> say(R.string.summary_not_connected, quoted(v.devices[0].name))
            else -> say(R.string.summary_none_connected)
        }
    }

    /** The small line on the tile. */
    fun tile(v: View): String {
        val connected = v.connected()
        val syncing = connected.filterNot { it.paused }
        return when {
            v.paused -> say(R.string.tile_paused)
            connected.isEmpty() -> say(R.string.tile_not_connected)
            syncing.isEmpty() -> say(R.string.refused_paused, quoted(connected[0].name))
            else -> syncing.joinToString { it.name }
        }
    }

    fun broken(damagedKey: Boolean) = say(if (damagedKey) R.string.broken_key else R.string.broken)

    fun state(s: DeviceState) = say(
        when (s) {
            DeviceState.CONNECTED -> R.string.state_connected
            DeviceState.CHECKING -> R.string.state_checking
            DeviceState.RECONNECTING -> R.string.state_reconnecting
            DeviceState.ASLEEP -> R.string.state_asleep
            DeviceState.NOT_REACHABLE -> R.string.state_not_reachable
        }
    )

    /** The second line of a device. Its name and state stand beside it. */
    fun deviceLine(d: Device, nowMs: Long): String {
        val why = d.why
        val parts = when {
            isThere(d) -> listOfNotNull(d.platform.ifEmpty { null }, d.path?.let(::path))
            d.state == DeviceState.NOT_REACHABLE && why != null -> listOf(why(why) ?: lastAnswer(d, nowMs))
            else -> listOf(lastAnswer(d, nowMs))
        }
        val paused = if (d.paused) listOf(say(R.string.paused_there)) else emptyList()
        return (parts + paused).joinToString(" · ")
    }

    /** What an opened row says besides, one sentence or fact each. */
    fun deviceDetail(d: Device, all: List<Device>, nowMs: Long): List<String> = buildList {
        if (d.state == DeviceState.NOT_REACHABLE) d.why?.let { add(advice(it)) }
        if (!isThere(d)) {
            val last = lastAnswer(d, nowMs)
            if (last !in deviceLine(d, nowMs)) add(last)
            if (d.platform.isNotEmpty()) add(d.platform)
        }
        val by = d.introducedBy
        add(
            when {
                by == null -> say(R.string.paired_here)
                else -> all.find { it.id == by }?.let { say(R.string.added_by, quoted(it.name)) }
                    ?: say(R.string.added_by_another)
            }
        )
        val version = d.version
        if (version != null) add(say(R.string.version_there, version))
        // It would have said so otherwise.
        else if (d.state == DeviceState.CONNECTED) add(say(R.string.version_there_old))
        if (d.hasOlderClip) add(say(R.string.has_older_clip))
    }

    private fun path(p: PathClass) = say(if (p == PathClass.LAN) R.string.path_lan else R.string.path_vpn)

    private fun why(w: Unreachable) = when (w) {
        Unreachable.NO_ANSWER -> null
        Unreachable.NOT_FOUND -> say(R.string.why_not_found)
        Unreachable.NOT_RUNNING -> say(R.string.why_not_running)
        Unreachable.CLOSED -> say(R.string.why_closed)
        Unreachable.WRONG_DEVICE -> say(R.string.why_wrong_device)
        Unreachable.VERSION -> say(R.string.why_version)
        Unreachable.NOT_TRUSTED -> say(R.string.why_not_trusted)
    }

    private fun advice(w: Unreachable) = say(
        when (w) {
            Unreachable.NO_ANSWER -> R.string.advice_no_answer
            Unreachable.NOT_FOUND -> R.string.advice_not_found
            Unreachable.NOT_RUNNING, Unreachable.CLOSED -> R.string.advice_open
            Unreachable.WRONG_DEVICE -> R.string.advice_wrong_device
            Unreachable.VERSION -> R.string.advice_version
            Unreachable.NOT_TRUSTED -> R.string.advice_not_trusted
        }
    )

    private fun lastAnswer(d: Device, nowMs: Long): String {
        val then = d.lastContactMs?.toLong() ?: return say(R.string.not_connected_yet)
        return say(R.string.last_answered, ago(then, nowMs))
    }

    /** Why an update came to nothing. */
    fun trouble(why: Trouble) = say(
        when (why) {
            Trouble.OFFLINE -> R.string.update_offline
            Trouble.SERVER -> R.string.update_server
            Trouble.CUT_OFF -> R.string.update_cut_off
            Trouble.NOT_OURS -> R.string.update_not_ours
            Trouble.DISK -> R.string.update_disk
            Trouble.NOT_ALLOWED -> R.string.update_not_allowed
            Trouble.BROKEN -> R.string.update_broken
        }
    )

    /** How looking for a version stands. "Newest" only right after somebody has looked. */
    fun checked(doing: Doing, checkedMs: Long?, nowMs: Long): String = when (doing) {
        Doing.Looking -> say(R.string.update_looking)
        is Doing.NotLooked -> trouble(doing.why)
        is Doing.Looked -> when (val found = doing.found) {
            UpdateFound.Newest -> say(R.string.update_newest)
            UpdateFound.Newer -> say(R.string.update_newer)
            is UpdateFound.NotForThisAndroid -> say(R.string.update_not_for_this, found.version)
        }
        else -> checkedMs?.let { say(R.string.update_checked, ago(it, nowMs)) } ?: say(R.string.update_not_checked)
    }

    /** How long ago, in the largest unit that says enough. */
    fun ago(thenMs: Long, nowMs: Long): String {
        val s = ((nowMs - thenMs) / 1000).coerceAtLeast(0)
        return when {
            s < 60 -> say(R.string.just_now)
            s < 3600 -> count(R.plurals.minutes_ago, (s / 60).toInt())
            s < 86_400 -> count(R.plurals.hours_ago, (s / 3600).toInt())
            else -> count(R.plurals.days_ago, (s / 86_400).toInt())
        }
    }

    fun clipKind(c: LastClip): String {
        val (w, h) = c.width to c.height
        return when {
            c.kind == ClipKind.TEXT -> say(R.string.kind_text)
            c.kind == ClipKind.LINK -> say(R.string.kind_link)
            w != null && h != null -> say(R.string.kind_image_size, w.toInt(), h.toInt())
            else -> say(R.string.kind_image)
        }
    }

    /** Where the last clip came from, or how far it got. Who has it leads. */
    fun clipStatus(c: LastClip, v: View): String {
        c.from?.let { from ->
            val d = v.devices.find { it.id == from } ?: return say(R.string.from_removed)
            return say(R.string.from_device, quoted(d.name))
        }
        val there = v.devices.mapNotNull { d -> c.deliveries[d.id]?.let { d to it } }
        val got = there.filter { it.second == Delivery.OnClipboard }.map { quoted(it.first.name) }
        // One that left before it could say whether its clipboard took it.
        val waiting = there
            .filter { (d, it) -> it == Delivery.Waiting || it == Delivery.Received && !isThere(d) }
            .map { quoted(it.first.name) }
        val busy = there.firstNotNullOfOrNull { (d, it) -> busy(d, it) }
        val trouble = there.firstNotNullOfOrNull { (d, it) ->
            (it as? Delivery.Refused)?.takeIf { isThere(d) }?.let { refused(d.name, it.reason) }
        }
        if (got.isEmpty() && busy == null && trouble == null) {
            return when {
                waiting.size == 1 -> say(R.string.not_received_yet, waiting[0])
                waiting.size > 1 -> count(R.plurals.not_received_yet_many, waiting.size)
                there.isEmpty() -> say(R.string.copied_here)
                else -> say(R.string.not_received)
            }
        }
        val received = when (got.size) {
            0 -> null
            1 -> say(R.string.received_by, got[0])
            else -> count(R.plurals.received_by_many, got.size)
        }
        val some = if (waiting.isEmpty()) null else count(R.plurals.some_waiting, waiting.size)
        return listOfNotNull(received, busy, trouble, some).joinToString(" · ")
    }

    private fun busy(d: Device, delivery: Delivery): String? = when (delivery) {
        is Delivery.Sending -> {
            val total = delivery.total.toLong()
            when {
                total > 0 -> {
                    val done = delivery.sent.toLong() * 100 / total
                    say(R.string.sending_to_percent, quoted(d.name), done.toInt())
                }
                else -> say(R.string.sending_to, quoted(d.name))
            }
        }
        Delivery.Received -> if (isThere(d)) say(R.string.sending_to, quoted(d.name)) else null
        Delivery.Retrying -> say(R.string.trying_again, quoted(d.name))
        else -> null
    }

    private fun refused(name: String, reason: RefusedBecause) = say(
        when (reason) {
            RefusedBecause.NEWER -> R.string.refused_newer
            RefusedBecause.PAUSED -> R.string.refused_paused
            RefusedBecause.TOO_LARGE -> R.string.refused_too_large
            RefusedBecause.TOO_OLD -> R.string.refused_too_old
            RefusedBecause.FAILED -> R.string.refused_failed
        },
        quoted(name),
    )

    /** What became of something sent by hand. */
    fun outcome(o: SendOutcome): String = when (o) {
        is SendOutcome.Sent -> say(R.string.sent_to, quoted(o.to))
        is SendOutcome.Sending -> say(R.string.sent_sending, quoted(o.to))
        SendOutcome.Waiting -> say(R.string.sent_waiting)
        is SendOutcome.Refused -> refused(o.by, o.reason)
        is SendOutcome.NotSent -> notSent(o.why)
        SendOutcome.Sensitive -> say(R.string.sent_sensitive)
        SendOutcome.AlreadyThere -> say(R.string.sent_already)
        SendOutcome.NoDevices -> say(R.string.sent_no_devices)
        SendOutcome.Paused -> say(R.string.sent_paused)
        SendOutcome.Failed -> say(R.string.sent_failed)
    }

    fun nothingToSend() = say(R.string.nothing_to_send)

    private fun notSent(why: NotSent) = say(
        when (why) {
            NotSent.TOO_LARGE -> R.string.not_sent_too_large
            NotSent.FILES -> R.string.not_sent_files
            NotSent.APP_DID_NOT_ANSWER -> R.string.not_sent_no_answer
            NotSent.REWRITE_LOOP -> R.string.not_sent_loop
        }
    )

    fun notice(n: Notice): String {
        val text = when (val k = n.kind) {
            is NoticeKind.DeviceAdded -> k.by?.let { say(R.string.notice_added, quoted(it), quoted(k.name)) }
                ?: say(R.string.notice_paired, quoted(k.name))
            is NoticeKind.DeviceRemoved -> k.by?.let { say(R.string.notice_removed_by, quoted(it), quoted(k.name)) }
                ?: say(R.string.notice_removed, quoted(k.name))
            is NoticeKind.RemovedByOther -> say(R.string.notice_removed_us, quoted(k.name))
            NoticeKind.NotSaved -> say(R.string.notice_not_saved)
            is NoticeKind.NotSent -> notSent(k.why)
            NoticeKind.ClipboardFailed -> say(R.string.notice_clipboard_failed)
        }
        val others = n.others.toInt()
        return if (others == 0) text else "$text ${count(R.plurals.notice_more, others)}"
    }

    fun pairingError(e: PairingError) = say(
        when (e) {
            PairingError.BAD_LINK -> R.string.error_bad_link
            PairingError.EXPIRED -> R.string.error_expired
            PairingError.WRONG_CODE -> R.string.error_wrong_code
            PairingError.TOO_MANY_TRIES -> R.string.error_too_many_tries
            PairingError.NOT_READY -> R.string.error_not_ready
            PairingError.UNREACHABLE -> R.string.error_unreachable
            PairingError.WRONG_DEVICE -> R.string.error_wrong_device
            PairingError.THIS_DEVICE -> R.string.error_this_device
            PairingError.NEEDS_UPDATE -> R.string.error_needs_update
            PairingError.TOO_MANY_DEVICES -> R.string.error_too_many_devices
        }
    )

    fun itWorks(name: String, way: Way) =
        say(if (way == Way.HERE) R.string.it_works_here else R.string.it_works_there, quoted(name))

    private fun isThere(d: Device) = d.state == DeviceState.CONNECTED || d.state == DeviceState.CHECKING

    private fun say(id: Int, vararg args: Any): String = res.getString(id, *args)

    private fun count(id: Int, n: Int): String = res.getQuantityString(id, n, n)

    companion object {
        /** Keeps a name written from right to left from turning the sentence around. */
        fun quoted(name: String) = "\u2068$name\u2069"
    }
}
