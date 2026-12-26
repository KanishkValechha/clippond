# Clippond on Android

Research date: 25 December 2026. Scope: Android only.

How to read the claims:

- **[source]** I read it in the source code or in official platform documentation.
- **[reported]** Someone else tested it or filed it. I did not reproduce it.
- **[assumed]** My inference or general knowledge. Test it before you rely on it.

I ran nothing on a phone or an emulator. Every device result below is somebody else's.

## The short answer

The Shizuku idea holds up. A process running as Android's `shell` user can read the clipboard in the background and gets a callback on every copy, on Android 13 to 17. The AOSP source allows it on purpose, and one project has logs of it working on a Galaxy A55 with One UI 8 and 9.

The clipboard part is solid. Keeping that process alive is the hard part. It dies on every reboot and every time Android restarts its debugging service, which on Samsung can happen when you plug in a cable or change the USB mode. The app has to restart it without help and say so when it can't.

My recommendation:

1. Put our own small helper inside the app and start it through the phone's wireless debugging. The user installs one app.
2. Use Shizuku for the first prototype, because it proves the clipboard part with the least code. Keep it afterwards as a second option for people who already run it.
3. Make the app good without any helper. Receiving is automatic for everyone. Sending without the helper takes one tap.
4. Kotlin and Compose for the app, services and helper. The shared Rust core does protocol, encryption and networking through UniFFI.
5. Ship on GitHub releases first, F-Droid second. Decide on Play later.

## 1. Can a shell process watch the clipboard?

### Why it works

Android lets an app read the clipboard in the background only if it holds `READ_CLIPBOARD_IN_BACKGROUND`, is the default keyboard, or is one of a few system services. The `com.android.shell` package requests that permission in every release I checked, from 13 to 17. **[source]** See the [Shell manifest](https://android.googlesource.com/platform/frameworks/base/+/refs/tags/android-17.0.0_r1/packages/Shell/AndroidManifest.xml) and [ClipboardService](https://android.googlesource.com/platform/frameworks/base/+/refs/tags/android-17.0.0_r1/services/core/java/com/android/server/clipboard/ClipboardService.java), which says "Shell can access the clipboard for testing purposes."

The system checks the same rule for each listener before it sends the callback. **[source]** So a shell process gets a real event for each copy. No polling.

We can't give the permission to our own app. On One UI, `pm grant` refuses with "managed by role", and an `appops` override doesn't help. **[reported, [clipsync-lab](https://github.com/harshp2008/clipsync-lab)]**

### The exact calls

A Shizuku UserService and our own `app_process` helper both run as uid 2000. The same helper class works for both.

1. Get the binder: `ServiceManager.getService("clipboard")`, then `IClipboard.Stub.asInterface(binder)`.
2. Ship an AIDL stub for `android.content.IOnPrimaryClipChangedListener`. It has one method, `oneway void dispatchPrimaryClipChanged()`.
3. Call `addPrimaryClipChangedListener`. When the callback fires, call `getPrimaryClip`. The callback carries no content.

The signatures changed once in this range **[source, [IClipboard.aidl](https://android.googlesource.com/platform/frameworks/base/+/refs/tags/android-17.0.0_r1/core/java/android/content/IClipboard.aidl) at each tag]**:

| Android | getPrimaryClip | addPrimaryClipChangedListener |
|---|---|---|
| 13 | `(pkg, userId)` | `(listener, pkg, userId)` |
| 14, 15, 16, 17 | `(pkg, attributionTag, userId, deviceId)` | `(listener, pkg, attributionTag, userId, deviceId)` |

`setPrimaryClip` follows the same pattern, with the `ClipData` first.

Pass these values:

- Package: `"com.android.shell"`. The service checks that the package belongs to the calling uid, so our own package name fails. **[source]**
- Attribution tag: `null`.
- User: `0` for the phone's main user. Work profiles and Samsung Secure Folder have other user ids, and we should leave them alone in version one.
- Device: `0`, the default device.

Reflection that fills arguments by type survives small signature changes. AirSync does this in its [Shizuku clipboard service](https://github.com/sameerasw/airsync-android/blob/main/app/src/main/java/com/sameerasw/airsync/shizuku/ClipboardUserService.kt). **[source]** I would write out the two known signatures, use the by-type version as a fallback, and show "not supported on this Android version" if both fail.

Hidden API limits don't apply inside a UserService, per the [Shizuku API readme](https://github.com/RikkaApps/Shizuku-API). **[source]** Don't add a hidden-API bypass library to the app. Nearclip says Google Play's pre-review [rejected its build because of one](https://github.com/ivLis-Studio/nearclip/pull/8), and passed after it switched to a plain UserService. **[reported]**

### What Samsung does differently

The best evidence is [clipsync-lab](https://github.com/harshp2008/clipsync-lab), a small Apache-2.0 project with unusually careful test logs. On a Galaxy A55, first on Android 16 and later on 17, its helper read text with another app in front and no taps. The event took [about 35 ms from helper to app](https://github.com/harshp2008/clipsync-lab/blob/main/docs/project/05-android.md). It also ran on a Galaxy tablet with One UI 8.5. **[reported]**

Samsung quirks to build for:

- **Samsung wraps the clipboard client.** scrcpy uses the normal `ClipboardManager` with a fake context and has needed [several Samsung fixes](https://github.com/Genymobile/scrcpy/issues/6224), including one for Samsung's hidden `semclipboard` service. Calling the binder directly avoids that code. **[source for scrcpy, assumed for the avoidance]**
- **Events without text.** One Galaxy user on Android 12 got callbacks but [null content](https://github.com/Genymobile/scrcpy/issues/6366). It is still open. **[reported]** If a read is empty while the phone is unlocked, try again once after 120 ms.
- **Double events and echoes.** One copy can fire twice. If the user has Samsung's own cross-device clipboard on, it posts the same clip again 0.4 to 1 second later, which can start a loop between devices. **[reported]** Hash each clip and ignore one we sent or received in the last few seconds.
- **Notes images.** Samsung Notes copies images as HTML that points to a private file. We can't read those. **[reported]**

Not every Samsung report is good. Sefirah on a Tab S9 [stopped detecting copies](https://github.com/shrimqy/Sefirah-Android/issues/89) after a reconnect. **[reported]** I read that as an app lifecycle bug, but I can't prove it.

### The two popups

**"Shell pasted from your clipboard."** AOSP shows this once per clip when another process reads it. The shell user isn't exempt. **[source]** Samsung reportedly [ships the setting off](https://www.phonearena.com/news/samsung-oneui-android-12-clipboard-access-notification_id139109) as "Alert when clipboard accessed", but that report covers One UI 4.1. **[reported]** Test it on the owner's phone. The helper is allowed to turn the setting off, but it is a privacy setting for the whole phone, so ask first and never change it silently.

**The "Copied" preview.** Normally this appears when we put a received clip on the phone. SystemUI skips it if the writer is `com.android.shell` and the clip carries `com.android.systemui.SUPPRESS_CLIPBOARD_OVERLAY=true`. **[source, 13 and 17]** So with the helper running, incoming clips can be silent. Input Leaf users [report it working](https://github.com/anasvhora284/input-leaf/issues/99) on a Galaxy A22 and a Z Fold7, for text and images. Without the helper, the preview shows every time.

### When the phone is locked

Reading returns null for everyone while the phone is locked, including shell. Writing still works. **[source]** That suits us. The phone can receive while locked, and nobody copies on a locked phone. Read the clipboard once on unlock to catch anything missed.

Android also clears the clipboard after 60 minutes. **[source]**

### Google is building this too

Android 17 QPR2 source contains a `universal_clipboard` feature that expires remote clips after 60 seconds. It is off by default and its companion-device flag is for system apps only. **[source]** We can't use it, but it may one day make part of this app redundant.

## 2. Keeping the helper alive

### What kills it

Everything started through adb lives in the same process group as `adbd`, the phone's debugging service. When `adbd` stops, Android kills the lot. `setsid`, `nohup` and double forks don't help. clipsync-lab [measured it on the A55](https://github.com/harshp2008/clipsync-lab/blob/main/docs/experiments/2026-12-07-helper-survives-adbd.md) with Android 17 **[reported]**:

| Event | Helper and Shizuku |
|---|---|
| Reboot | Dead (follows from the design, not measured) |
| USB mode change, such as charging to file transfer | Dead every time |
| `adb tcpip` or `adb usb` | Dead every time |
| Wireless debugging turned off or on | Alive |
| Wi-Fi off or on | Alive |
| Screen off and lock | Alive |

Shizuku has the same weakness because it starts the same way. Other Galaxy owners say Shizuku [dies when the screen locks](https://github.com/RikkaApps/Shizuku/issues/1454). The fix they report is Developer options, Default USB configuration, "Charging phone only". AOSP's shell can set the same kind of default with [`svc usb setScreenUnlockedFunctions`](https://android.googlesource.com/platform/frameworks/base/+/refs/tags/android-17.0.0_r1/cmds/svc/src/com/android/commands/svc/UsbCommand.java) and no value. **[source]** If Samsung honours it, our helper can do this and save the user a step. **[assumed]**

Once the helper runs, it no longer needs Wi-Fi or wireless debugging. AOSP stops `adbd` only when both USB debugging and wireless debugging are off. **[source, AdbService in android17-release]** So the app can switch wireless debugging on, start the helper, then switch it off again while USB debugging stays on. That closes the network port for most of the day. I would make it the default if it passes on the owner's phone.

### Shizuku today

| Version | State | Notes |
|---|---|---|
| [Official Shizuku](https://github.com/RikkaApps/Shizuku) 13.6.0 | Last release May 2025, last commit June 2025 | On Play. Apache-2.0. On One UI 9 it [lists no authorised apps](https://github.com/RikkaApps/Shizuku/issues/2681) **[reported]** |
| [thedjchi fork](https://github.com/thedjchi/Shizuku) 13.7.0 | July 2026, maintainer has paused work | Better start on boot, watchdog |
| [Shizuku-Next](https://github.com/rushiranpise/Shizuku-Next) 14.0.47 | Released 20 December 2026, active | Same API. Different signing key, so the user must uninstall the others |

Setup needs no computer on Android 11 or later. Start on boot without root needs Android 13 or later, a trusted Wi-Fi network and the `WRITE_SECURE_SETTINGS` permission, which Shizuku grants itself. The official version waits only 3 seconds for the connection. **[source]**

The client library is MIT and still gets updates. **[source]**

I don't want the main path of this app to depend on that table. The original looks abandoned, one fork is paused, and the third is mostly one person.

### Should we build our own?

Yes, after the prototype. It removes a second app, a second permission dialog and a second thing that can be stopped. It also lets our app restart the helper when it needs to.

clipsync-lab shows the size of the job: about 800 lines of Kotlin for the adb client and pairing, plus a 180-line helper. Pairing and automatic relaunch passed on the tablet. Relaunch also passed on the A55, taking about 3 seconds in 7 of 8 runs. **[reported]** Nobody has published a reboot test of this design that I could find.

| Option | Licence | View |
|---|---|---|
| [libadb-android](https://github.com/MuntashirAkon/libadb-android) | GPL-3.0-or-later or Apache-2.0 | Quickest start. Depends on an LGPL library and says it has had no security audit |
| The approach clipsync-lab takes | Apache-2.0 | Small, tested on Samsung. Shows it can be done. We learn from it and credit it, but write our own |
| Our own adb client in the Rust core | Ours | Possible later. No user benefit now |

The helper needs protection. Anything that can talk to it can read the clipboard. It should hand its binder only to our app, check our uid on every call, and exit when our app is uninstalled. It should offer clipboard calls only, never a general "run this command" call.

### Two risks nobody controls

**Google may tighten this.** A report from a newer Pixel build says changing the wireless debugging setting now [needs `MANAGE_DEBUGGING`](https://github.com/RikkaApps/Shizuku/issues/2869), which normal apps can't hold. **[reported]** I checked the Android 17 release and QPR2 source and neither enforces it. **[source]** If it lands, the app can't turn wireless debugging back on. The user would have to do that by hand after each reboot.

**Leaving debugging on has a cost.** Some banking apps refuse to run with Developer options on. **[assumed]** Say so before setup.

## 3. Setup, as the user sees it

### Automatic mode with our own helper

This is the smoothest realistic path on a Galaxy with Android 13 or later. The app shows one step at a time, opens the right settings page and detects when the step is done.

1. Install the app. If Samsung's Auto Blocker is on, it blocks this. The download page must say so: Settings, Security and privacy, Auto Blocker, off. Also switch off "Turn on automatically", or it comes back.
2. Scan the QR code on the computer. The devices are now paired and receiving already works.
3. Allow notifications.
4. Allow the app to run in the background. One system dialog.
5. Choose "Automatic" or "One tap". The app explains the difference in two sentences. "One tap" ends setup here.
6. Turn on Developer options: tap Build number seven times and enter the PIN.
7. Turn on USB debugging and accept the warning.
8. Turn on Wireless debugging, tick "Always allow on this network", tap Allow.
9. Tap "Pair device with pairing code". Pull down the shade and type the six digits into our notification.
10. Copy any word. The screen shows a green tick when the computer has it.

Between steps 9 and 10 the app does the rest: it pairs, grants itself `WRITE_SECURE_SETTINGS`, starts the helper and sets the USB default if Samsung allows it. If the lock test later shows the helper dying, the app asks for the USB setting by hand.

I expect 2 to 4 minutes for a first-time user. **[assumed]** Steps 6 to 9 are the ugly part and Android gives us no way around them. Don't hide that. "This takes about three minutes and you do it once" is honest and people will accept it.

Two ideas could shorten it, both **[assumed]** and worth a day of testing:

- **QR instead of digits.** Wireless debugging also has "Pair device with QR code". The computer could show that QR and send the phone app's public key during pairing. The user scans instead of typing.
- **Cable setup.** The desktop app runs the commands over USB. The user still needs Developer options and one "Allow USB debugging" prompt. It doesn't pair the phone app itself, so it wouldn't cover recovery after a reboot.

### Automatic mode with Shizuku

Steps 1 to 5 stay the same. Then:

1. Install Shizuku or Shizuku-Next.
2. Do steps 6 to 9 above, but in Shizuku's screens.
3. Go back to Shizuku and tap Start.
4. Go back to our app, tap "Use Shizuku" and allow it in the dialog.
5. In Shizuku, turn on start on boot and set its battery use to Unrestricted.

[Sammy Guru's Galaxy guide](https://sammyguru.com/how-to-set-up-shizuku/) also tells users to disable the adb authorisation timeout and Samsung's scheduled auto restart, and warns that One UI 9 may flag Shizuku as a risk. **[reported]** That is a second app and roughly five more actions than our own helper. It's fine for people who already have it.

## 4. After a reboot

Receiving comes back after the first unlock, because our service can start on boot and writes need no helper. Automatic sending needs the helper again:

1. The phone restarts. The user unlocks it once.
2. The service starts, reconnects to paired devices and pulls the newest clip.
3. The app waits for a trusted Wi-Fi network, turns on wireless debugging, starts the helper and turns wireless debugging off.
4. It reads the clipboard once, so a copy made in the gap still goes out.

Target: helper running within 10 seconds of Wi-Fi connecting. A user on known Wi-Fi should notice nothing. **[assumed, reboot untested]**

It can't work away from trusted Wi-Fi. Android 17 [refuses wireless debugging](https://android.googlesource.com/platform/frameworks/base/+/refs/tags/android-17.0.0_r1/services/core/java/com/android/server/adb/AdbDebuggingManager.java) without a Wi-Fi network and asks the user about unknown ones. **[source]** Shizuku-Next has an experimental start without Wi-Fi, but only up to Android 16. If you reboot on a train, sending takes one tap until you get home, and that needs a route to the computer that works outside the home network. The other reports cover that part.

The app must say that plainly. If the helper is missing for 15 seconds, change the existing notification. Don't add a second one and don't make a sound:

| State | Text | Button |
|---|---|---|
| Working | Clippond is on | Pause |
| Helper restarting | Nothing for the first 15 seconds | |
| No trusted Wi-Fi | Automatic sending is paused until you're on your own Wi-Fi | Send clipboard |
| Setup broken | Automatic sending stopped. Receiving still works. | Fix, Send clipboard |
| No device reachable | Your computer isn't reachable | Retry |

Say "Receiving still works" only while a device is actually connected.

Three details matter here:

- After a force stop, Android won't start the app on boot until the user opens it. **[source, Android documentation]**
- The adb authorisation expires after 7 days without use. The helper can set `adb_allowed_connection_time` to 0 to stop that. **[source]** Ask during setup.
- Change the adb settings only when the value differs. On a Z Fold7, writing `ADB_ENABLED=1` again [restarted `adbd`](https://github.com/thedjchi/Shizuku/issues/324) and killed everything. **[reported]**

## 5. Without the helper

This mode has to be good enough to recommend, because many people will stop at step 5. Receiving is fully automatic. For sending:

| Method | Taps | How it gets the content |
|---|---|---|
| "Send to computer" in the text selection menu | Select, then one tap, sometimes behind the three-dot menu | `ACTION_PROCESS_TEXT` hands us the text. No clipboard needed |
| Share sheet | Share, then our icon | `ACTION_SEND` hands us the text, link or image |
| Quick Settings tile | Copy, swipe down, tap | Clipboard read |
| Notification button | Copy, swipe down, tap | Clipboard read |

The first two skip the clipboard and can't fail on focus rules. They are the best fallback and cost very little code.

The tile needs a trick. A read inside `TileService.onClick` returns null. The tile has to open a tiny transparent activity, which can read once it has window focus. In `onCreate` it is still too early. clipsync-lab confirmed both on the A55 with Android 17. **[reported]** So:

1. In `onClick`, call `startActivityAndCollapse(PendingIntent)`. The older `Intent` version throws for apps that target Android 14 or later. **[source, [tile documentation](https://developer.android.com/develop/ui/views/quicksettings-tiles)]**
2. Read in `onWindowFocusChanged(true)`.
3. Send, show a short "Sent" toast, finish the activity with no animation.

The notification button works the same way through `PendingIntent.getActivity`. On Android 13 or later, `requestAddTileService()` lets the user add the tile from one dialog.

Things I would skip:

- **Our own keyboard.** The default keyboard can read in the background, but nobody should switch keyboards for this.
- **An invisible overlay with `READ_LOGS`.** This is the ClipCascade and KDE Connect method. It fails most on Samsung.
- **An accessibility service.** It asks for far more access than the job needs, and Play requires a disclosure and a declaration for it.

## 6. Staying connected

### Service type

Use a `connectedDevice` foreground service. It has no time limit, can start on boot and matches what we do. It needs `FOREGROUND_SERVICE_CONNECTED_DEVICE` plus a related permission such as `CHANGE_NETWORK_STATE`. **[source, [service types](https://developer.android.com/develop/background-work/services/fgs/service-types)]**

`dataSync` is wrong for this. It [stops after 6 hours a day](https://developer.android.com/develop/background-work/services/fgs/timeout) and can't start on boot in apps targeting Android 15 or later. **[source]** `specialUse` would work but invites extra Play review for no gain.

### Doze and Samsung battery limits

In deep sleep, Android cuts network access for apps that aren't exempt. Exempt apps [keep the network](https://developer.android.com/training/monitoring-device-state/doze-standby). **[source]** So the app asks for the battery exemption during setup. In automatic mode the helper can add it, as QDuoDroid does. **[source]**

Samsung puts unused apps to sleep after about 3 days, and into deep sleep after about 16. Deep sleep blocks all background work. Samsung says foreground services of apps that target Android 14 or later [work as intended](https://developer.samsung.com/mobile/app-management.html) since One UI 6, and documents an intent that opens the "Never sleeping apps" list. **[source, Samsung documentation]** Show that step only if the service actually gets killed. It isn't worth a setup screen for everyone.

### Sending

People copy with the screen on, so the phone isn't in deep sleep when it sends. Keep one connection open to each device and send on it at once. Two rules keep it fast:

- **Don't trust an old connection.** After a 15-second Wi-Fi drop, clipsync-lab saw a clip wait [about 13 seconds](https://github.com/harshp2008/clipsync-lab/blob/main/docs/experiments/2026-12-08-embedded-tailscale.md) for TCP to retry. After a longer drop, a new connection delivered it in under 5. **[reported]** If the other side doesn't confirm within 500 ms, open a second connection and send again. Clip ids make duplicates harmless.
- **Reconnect on events.** Use the network callback and screen-on. Never poll.

### Receiving while locked

This works if the app is exempt from Doze, since writes are allowed on a locked phone. Delivery may lag a little while the phone sleeps. That is fine, because nobody is pasting. The rule that matters is this: on screen-on, the phone asks each connected device for its newest clip. The clip is then there by the time the user has unlocked and opened an app. It also means we don't need to wake a sleeping phone for every copy on the Mac, which saves battery on both sides.

### Finding devices

Use Android's `NsdManager` for discovery and pass addresses to Rust. Remember the last address of every paired device and try it first, because it is faster than discovery and works on networks that block multicast. Hold a multicast lock only during a search. **[assumed]**

### Local network permission

From Android 17, apps that target API 37 need the [`ACCESS_LOCAL_NETWORK`](https://developer.android.com/privacy-and-security/local-network-permission) runtime permission for any local connection, including discovery. Without it, TCP times out and UDP fails. Apps that target 36 or lower still get access from `INTERNET`. **[source]**

Target API 36 for now. It removes a dialog from setup, and Play accepts it for new apps today. Build the permission screen anyway, because we will need it when Play raises the minimum.

### Budgets

These are targets I propose, not measurements.

| What | Target |
|---|---|
| Copy on phone to text on the computer's clipboard, same Wi-Fi, screen on | Half within 150 ms, 95% within 500 ms |
| Helper event to app | Under 50 ms. clipsync-lab saw about 35 |
| 1 MB image, same Wi-Fi | Under 1 second |
| Tap on the tile to "Sent" | Under 700 ms |
| Newest clip ready after screen-on | Under 1 second |
| Helper restart on known Wi-Fi | Under 5 seconds, 10 after a reboot |
| Battery | Under 1% a day, which is about 2 mAh an hour on a 5,000 mAh phone |
| Wakelocks | Only during a transfer, 10 seconds at most |

The battery target looks safe. Android's own estimate for clipsync-lab's service was [0.19 mAh over an hour](https://github.com/harshp2008/clipsync-lab/blob/main/docs/experiments/2026-12-08-embedded-tailscale.md). But the screen was on and it wasn't a measured drain, so treat it as a hint. **[reported]** The helper costs close to nothing because it sleeps until the system calls it. The keepalive is the real cost. Start at 30 seconds with the screen on and several minutes with it off, then tune with `dumpsys batterystats`.

## 7. Sensitive clips, images and sizes

**Passwords.** Since Android 13, password managers mark clips with `android.content.extra.IS_SENSITIVE` in the clip description extras. Skip those by default. Offer a setting for people who want them synced, and set the same flag when we write such a clip so Android hides the preview. Not every app sets the flag, so tell users that. Clip text must never reach a log.

**Images.** A copied image is a link to another app's content provider, not the image itself. When the helper calls `getPrimaryClip`, Android gives read access to the shell package. The normal `ContentResolver` fails in this process. The route that works:

1. `IActivityManager.getContentProviderExternal(authority, userId, token, tag)`.
2. `IContentProvider.openFile(...)` with an `AttributionSource` for uid 2000 and `com.android.shell`.
3. Pass the file descriptor to the app. Don't pass the bytes in a call, because Binder allows about 1 MB in total.

I read this in clipsync-lab's [ShellContent.kt](https://github.com/harshp2008/clipsync-lab/blob/main/android/app/src/main/java/app/clipsync/android/helper/ShellContent.kt), and its author ran it on the A55. **[source for the code, reported for the result]** scrcpy still has no image clipboard, so this is less proven than text. Open the image straight after the event, because access can end when the clipboard changes.

To put a received image on the phone, save it in the app's cache and share it through our own `FileProvider`. If the helper writes the clip, first give `com.android.shell` read access to that link.

**Limits I would start with:** text up to 1 MB, images up to 25 MB. Send text over about 100 KB through a file descriptor too. Fetch large images over mobile data only if the user allows it.

## 8. Architecture

### Kotlin plus a Rust core

| Kotlin | Rust, shared with desktop |
|---|---|
| Compose UI, notifications, tile, share targets | Pairing and device identity |
| Foreground service, network callbacks, boot start | Encryption and connections |
| Clipboard reads and writes | Message format, clip ids, echo guard |
| Helper, adb pairing | Image transfer, retry rules |
| Discovery through `NsdManager` | Which clip is newest |

Pure Kotlin would make a simpler Android build. But then two code bases must agree on encryption, pairing and echo rules forever, and the bugs that hurt in this kind of app are exactly the disagreements. Write that part once.

[UniFFI](https://github.com/mozilla/uniffi-rs) 0.33.0 generates the Kotlin side and [cargo-ndk](https://github.com/bbqsrc/cargo-ndk) 4.1.2 builds the libraries. Pass whole clips and events across the boundary, and file descriptors for images. Build with NDK 28 or later so the library supports 16 KB memory pages.

Keep the helper in plain Kotlin with no Rust and no network access. It does four things: listen, read, write, open an image. A process with shell rights should be small enough to read in ten minutes.

One interface keeps the modes apart:

```kotlin
interface ClipboardSource {
    val state: StateFlow<SourceState>   // Running, Restarting, NeedsWifi, NeedsSetup, Unsupported
    val clips: Flow<LocalClip>
    suspend fun write(clip: RemoteClip): WriteResult
}
```

It has three versions: our own helper, Shizuku, and manual. The rest of the app doesn't know which one is active.

### Distribution

| Channel | View |
|---|---|
| GitHub releases, updates through Obtainium | First. No reviewer to argue with |
| F-Droid | Second. The Rust build needs reproducible build work |
| Google Play | Later, maybe. Shizuku and apps that use it are there. I found no rule that names a built-in adb client, so assume it's a risk |

If we go to Play, ship a build with Shizuku and manual mode only. The `connectedDevice` service and the battery exemption both need a written reason there.

Google's [developer verification](https://developer.android.com/developer-verification) affects sideloading too. It started on 30 September 2026 for participating stores in Brazil, Indonesia, Singapore and Thailand, and goes worldwide in 2027. **[source, Google documentation]** Our options:

- A full account costs $25 and needs ID. Anyone can then install the app normally.
- A [limited distribution account](https://developer.android.com/developer-verification/guides/limited-distribution) is free, needs no government ID and covers up to 50 devices.
- Unverified apps stay installable through adb, or through an "advanced flow" with a restart and a one-day wait. Few people will do that.

For a public app, get the full account and register the package name before the 2027 rollout. For the prototype, nothing is needed.

## 9. First prototype

The prototype answers one question. Does copying on the owner's Samsung reach the Mac by itself, all day? Keep Rust, encryption and design out of it.

### Test zero, no code

This takes about 20 minutes and tells us most of what we need. Install `scrcpy`, connect the phone by USB and run:

```bash
scrcpy --no-video --no-audio
```

Keep the phone unlocked and leave scrcpy running. scrcpy syncs the clipboard even with video off. **[source]** Open any app on the phone, copy a word, then paste on the Mac. **Pass:** the word arrives 10 times out of 10, with no clicks in the scrcpy window. Write down whether a "pasted from your clipboard" popup appears. Also note the model, One UI version and Android version.

If it fails, build step one before giving up. scrcpy goes through Samsung's clipboard wrapper and our helper would not, so a scrcpy failure is a bad sign but not proof.

### Step one, clipboard helper through Shizuku

A single-screen app with a UserService, the `connectedDevice` service and a plain TCP connection to a small receiver on the Mac. Test text only and use fake content, since it isn't encrypted.

| Test | Pass | Emulator or Samsung |
|---|---|---|
| Copy with another app in front, 50 times | 50 arrive, none twice | Both |
| Same test on Android 13, 14, 16 and 17 | Signatures resolve on each | Emulator |
| Time from copy to arrival | Half under 150 ms, 95% under 500 ms | Samsung |
| Screen off for 30 minutes, unlock, copy | Arrives | Samsung |
| Leave overnight off the charger, then copy | Arrives with no app opened | Samsung |
| Mac to phone while locked | Paste works after unlock | Both |
| Clip marked sensitive | Not sent | Both |
| Copy an image in Gallery and in Chrome | Same image on the Mac | Samsung |
| Samsung cross-device clipboard on | No loop, no duplicates | Samsung |
| Popup check | Know which popups show, and when | Samsung |

### Step two, our own helper

Swap Shizuku for the built-in helper and keep everything else.

| Test | Pass | Emulator or Samsung |
|---|---|---|
| Full setup by someone who hasn't seen it | Done in under 5 minutes, no questions | Samsung |
| Reboot on home Wi-Fi, 5 times | Copy works within 10 seconds of Wi-Fi, 5 of 5 | Samsung |
| Reboot with Wi-Fi off | Notification is right, tile sends once a network is back | Samsung |
| Plug in USB, switch to file transfer, unplug | Helper back within 5 seconds on Wi-Fi | Samsung |
| Wireless debugging off after launch, then lock | Helper still alive after 8 hours | Samsung |
| 24 hours of normal use | Under 1% battery for our app | Samsung |
| Tile, share and text menu with no helper | Each sends with one tap | Both |
| Forced Doze | Newest clip arrives after wake | Both |

**Go or no-go.** Build automatic mode as the main path if the overnight, reboot and USB tests all pass. If only the overnight test passes, ship automatic mode with a clear warning about reboots. If the overnight test fails, lead with one-tap mode and call automatic mode experimental.

An emulator can't tell us anything about One UI, Auto Blocker, USB behaviour, battery or Samsung's cross-device clipboard. Everything that could sink this plan needs the real phone.

### Setup on this Mac, command line only

I installed nothing. The Mac has Homebrew and Rust, but no adb, Gradle or Android SDK. Package names below come from Homebrew and Google's repository lists.

```bash
# Java 21, SDK tools, Gradle, scrcpy
brew install openjdk@21 gradle scrcpy
brew install --cask android-commandlinetools

# Add these to ~/.zshrc
export JAVA_HOME="$(brew --prefix openjdk@21)/libexec/openjdk.jdk/Contents/Home"
export ANDROID_HOME="$(brew --prefix)/share/android-commandlinetools"
export PATH="$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$PATH"

# SDK, build tools, adb, emulator, NDK
sdkmanager --licenses
sdkmanager "platform-tools" "emulator" \
  "platforms;android-36" "build-tools;36.1.0" "ndk;28.2.13676358"

# One old and one new test phone. For the full signature test, add android-34 and android-36 the same way
sdkmanager "system-images;android-33;google_apis;arm64-v8a" \
           "system-images;android-37.0;google_apis;arm64-v8a"
avdmanager create avd -n clip33 -k "system-images;android-33;google_apis;arm64-v8a"
avdmanager create avd -n clip37 -k "system-images;android-37.0;google_apis;arm64-v8a"

# Rust for Android. Not needed until after the prototype
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --version 4.1.2
```

For test zero alone, `brew install scrcpy` and `brew install --cask android-platform-tools` are enough. If you later install the full SDK, remove that cask so only one `adb` is on the path.

Daily commands:

```bash
emulator -avd clip37
./gradlew installDebug
adb pair <phone-ip>:<pairing-port>     # code from the Wireless debugging screen
adb connect <phone-ip>:<connect-port>
adb logcat -s Clippond
adb shell dumpsys deviceidle force-idle   # force Doze, undo with "unforce"
adb shell dumpsys batterystats --reset
```

One warning for the USB tests. Running `adb` over a cable can itself change the USB mode and kill the helper. Run survival tests over wireless adb or with the phone unplugged.

## 10. Risks, worst first

1. **The helper dies and stays dead.** Reboots away from Wi-Fi guarantee it, and USB changes cause it on Samsung. Fast restart, honest status and a good one-tap mode are the answer.
2. **Google or Samsung close the door.** `MANAGE_DEBUGGING` would end automatic recovery after a reboot. Auto Blocker already blocks setup when on. The app must still be useful in one-tap mode.
3. **Setup loses people.** Ten steps with a developer menu in the middle. Receiving has to work by step 2 so they see value first.
4. **One UI is closed source.** My evidence is one A55, one tablet and scattered reports. The owner's phone may differ. Test zero settles most of it.
5. **A shell process is a real security responsibility.** Keep it tiny, check callers and give it no network.
6. **Verification in 2027.** Without a registered developer, normal installs will get much harder.

## What I could not confirm

- Recovery after a phone reboot with a built-in helper. No published test found.
- The clipboard popup default on One UI 8 and 9.
- Measured battery drain with the screen off, for any app of this kind.
- Whether Samsung honours the USB default set from shell.
- Google Play's view of a built-in adb client.
- Whether the owner's phone needs the "Charging phone only" setting.
