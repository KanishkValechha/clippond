package app.clippond

import app.clippond.rust.ClipKind
import app.clippond.rust.Delivery
import app.clippond.rust.Device
import app.clippond.rust.DeviceState
import app.clippond.rust.LastClip
import app.clippond.rust.Notice
import app.clippond.rust.PathClass
import app.clippond.rust.Unreachable
import app.clippond.rust.View

fun device(
    name: String,
    state: DeviceState = DeviceState.CONNECTED,
    why: Unreachable? = null,
    lastContactMs: ULong? = null,
    paused: Boolean = false,
    hasOlderClip: Boolean = false,
    introducedBy: String? = null,
    introduced: List<String> = emptyList(),
    version: String? = "0.1.2",
) = Device(
    id = "id of $name",
    name = name,
    platform = "macOS",
    state = state,
    reason = null,
    why = why,
    path = PathClass.LAN,
    rttUs = null,
    lastContactMs = lastContactMs,
    paused = paused,
    hasOlderClip = hasOlderClip,
    introducedBy = introducedBy,
    introduced = introduced,
    version = version,
)

fun view(
    vararg devices: Device,
    paused: Boolean = false,
    last: LastClip? = null,
    notices: List<Notice> = emptyList(),
) = View("Pixel", paused, 48653u, devices.toList(), last, null, notices)

fun sent(vararg to: Pair<Device, Delivery>, preview: String = "a made-up text") =
    LastClip("id of the clip", ClipKind.TEXT, null, null, null, to.associate { (d, how) -> d.id to how }, preview)
