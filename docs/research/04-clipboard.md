# Reading, watching and writing the system clipboard

Research date: 25 December 2026. Scope: macOS, Linux and Windows clipboard access. UI, networking and Android are in the other reports. The owner's priority is user experience and performance, so those decide every trade-off here.

Labels:

- **[measured]** I ran it on this Mac (Apple silicon, macOS 27.2.1 build 26B131, Rust 1.100.1).
- **[read]** I read it in source code, official docs or a developer's report. I did not run it.
- **[assumed]** My judgement. Check it before relying on it.

Nothing here was run on Linux or Windows. All my tests used private, uniquely named pasteboards. On the user's real pasteboard I read only the change number.

## 1. Recommendation

| System | How we notice a copy | How we read and write |
|---|---|---|
| macOS | Poll `changeCount`, 100 ms while the user is active, slower when idle, stopped when locked or when no device is connected | A small helper process does all pasteboard work on its main thread. The app kills it if a read hangs |
| Linux: KDE, COSMIC, Sway, Hyprland, niri | Events from `ext-data-control-v1`, falling back to `wlr-data-control` | Same protocol, in-process. Never run `wl-copy` or `wl-paste`, never create a window |
| Linux: GNOME on Wayland | XFIXES events through XWayland | Same X11 code as below. Offer a GNOME Shell extension later |
| Linux: X11 | XFIXES events | X11 selections with our own serving thread |
| Windows, later | `AddClipboardFormatListener` | Win32 clipboard, with short retries |

Write thin backends of our own behind one Rust trait. Use `objc2-app-kit`, `wayland-client`, `x11rb` and `windows` for the system calls. None of the ready-made clipboard crates covers watching, exact PNG bytes, several formats at once and privacy markers together.

Four rules protect the user's experience:

1. Put finished data on the clipboard, never a promise to fetch it later. Paste is then always local.
2. Read type names first, then decide. Read only the formats we will send.
3. Never read an item that came through Apple's Universal Clipboard unless the user asks for it.
4. Never open a window, take focus or start a command line tool to reach the clipboard.

## 2. Budgets

| | Target | Fail above | Basis |
|---|---|---|---|
| macOS, copy to noticed, user active | median 60 ms, worst 110 ms | 150 ms | [measured] at 100 ms polling |
| macOS, copy to noticed after a quiet spell | 500 ms worst | 1 s | [assumed] from the poll interval |
| Linux and Windows, copy to noticed | 10 ms | 50 ms | [assumed], event driven |
| Settle time before reading | 20 ms | 100 ms | [assumed], see section 3 |
| macOS CPU, user active | 0.12% of one core, 10 wakeups/s | 0.3%, 20 wakeups/s | [measured] |
| macOS CPU, user away | 0.02%, 1 wakeup/s | 0.05%, 2 wakeups/s | [measured] |
| Locked, asleep, or no device connected | 0 wakeups | 0.1 wakeups/s | [assumed] |
| Linux and Windows CPU when idle | 0 wakeups | 0.1 wakeups/s | [assumed] |
| Write text locally | 1 ms | 10 ms | [assumed] |
| Write a 50 MB image locally | 15 ms | 50 ms | [measured] on macOS |
| Longest wait for another app's data | 2 s, then give up | 2 s | Policy |
| Helper process memory on macOS | 3 MB | 10 MB | 2 MB [measured] while only polling |

## 3. macOS

### Watching

`NSPasteboard` has no public change event, so every clipboard app polls `changeCount`. The system libraries contain internal message names such as `com.apple.pboard.paste-general-notification` [measured by searching the binaries], but nothing public. Don't build on those.

The change number is cheap to read. In a tight loop it cost 0.7 µs per call. In a real timer the wakeup costs more than the call. Each row is one 25 second run, except the latency columns, which come from separate 20 second runs with a second process writing [measured].

| Interval | CPU, one core | Wakeups/s | Median delay | Worst delay |
|---|---|---|---|---|
| 50 ms | 0.25% | 20 | 20 ms | 56 ms |
| 100 ms | 0.11% | 10 | 70 ms | 103 ms |
| 250 ms | 0.05% | 4 | 133 ms | 241 ms |
| 500 ms | 0.02% | 2 | 200 ms | 488 ms |
| 1 s | 0.01% | 1 | not run | not run |

Each latency run had 22 to 25 copies, so treat the medians as rough. The system's energy counter returned zero, so I have no battery figure. Timer leeway made no visible difference on this busy Mac.

macOS did not slow the timer of a background app. An ad-hoc signed app without a Dock icon polled every 100 ms for 100 seconds, and its longest gap was 113 ms [measured]. Repeat this on battery and in Low Power Mode.

**Adaptive polling.** `CGEventSource.secondsSinceLastEventType` tells us how long ago the user last pressed a key or clicked. It worked in an app without Input Monitoring permission [measured], costs about 2 µs warm, and does not say which key. Use key presses and mouse button releases. Don't use "any event", because on this Mac something produced events about once a second.

| State | Interval |
|---|---|
| Key or click in the last 3 s | 100 ms |
| Quiet for 3 to 60 s | 500 ms |
| Quiet for over 60 s | 1 s |
| Screen locked, display asleep, or another user's session | Stopped. Check once on return |
| No device connected, or sync paused | Stopped. Check once on connecting |

Also check at once when the user switches apps (`NSWorkspace.didActivateApplicationNotification`), because people often copy and then switch. Never ask for Input Monitoring or Accessibility to catch Command-C. The saving is a few tens of milliseconds and the prompt is alarming.

**The change number moves before the data arrives.** `clearContents` raises it, and the writes that follow do not. With a 30 ms gap between clearing and writing, a 10 ms poller saw an empty clipboard in all 20 tries. Even normal back-to-back writes were caught empty 3 times in 25 at one setting [measured]. So after a change:

1. Read the type names. If there is nothing useful, try again after 10, 25, 50 and 100 ms.
2. Wait 20 ms and read the names again, in case the app is still adding formats.
3. Read the data, then check that the number has not moved. If it has, start over.

### Threads

Two threads that both read a pasteboard crash the process. I reproduced it in 8 seconds, with another process writing. The crash is in AppKit's type cache, `-[NSPasteboard _updateTypeCacheIfNeeded]` [measured].

| Setup | Result [measured] |
|---|---|
| Threads that only read `changeCount` | No crash |
| One reading thread and one `changeCount` thread | No crash in 8 s |
| Two reading threads | Crash |
| Eight threads, one writing | Crash, with shared or separate objects |
| One background thread doing everything | No crash in 6 s |

This is the competitor's bug. [ClipCascade crashed twice in three days](https://github.com/Sathvik-Rao/ClipCascade/issues/173) while polling from a background thread [read]. Its own lock did not help, because AppKit's main thread does not take that lock. Another project hit [the same stack I did](https://github.com/clintcan/macrdp/pull/144) [read]. Apple has [told a developer](https://mjtsai.com/blog/2026/08/03/nspasteboard-crashes-when-handling-file-promises/) that `NSPasteboard` is not safe off the main thread, although the docs don't say so [read, second hand].

Rule: one process, one thread, the main one.

### Slow and stuck data

An app can promise data and produce it only when someone reads it. Reading then waits for that app. Against a private pasteboard [measured]:

- An owner that took 3 s to answer blocked the reader for 3.0 s.
- An owner that never answered blocked the reader for **120 s per read**, then returned nothing.
- Reading the type names stayed fast, 2 to 28 ms.
- If the owner had quit, the read returned nothing in 3 ms.

A read cannot be cancelled. If it runs on the UI's main thread, the popup freezes for up to two minutes. It cannot move to another thread either, for the reason above.

**So use a helper process.** I killed a stuck reader after 2 s. A fresh process then read the types in 2 ms and replaced the clipboard in 0.3 ms [measured]. A Rust process that only polls used 2 MB of memory [measured].

This adjusts the UI report, which puts everything in one process on macOS. Keep that design, and add one child process started from the same app bundle. The app sends it requests over a pipe, waits at most 2 s, and restarts it if it hangs. After a timeout, skip that clip and don't retry it. macOS should credit the child's access to the parent app [assumed]. Test this before relying on it.

Reading has a cost for the other app too. My test owner had to run the promise on its own main thread. Asking Excel or Photoshop for every format could make them stutter [assumed], so ask for as few as possible.

### Pasteboard privacy

Apple announced in 2025 that macOS would [show an alert when an app reads the clipboard](https://developer.apple.com/documentation/updates/appkit) without a paste action. The states are in Apple's header: default, ask, always allow and always deny [read, in the local SDK]. Named pasteboards always allow access.

**As far as I can tell, macOS 27.2.1 does not enforce this.** The evidence:

| Source | Finding |
|---|---|
| [Apple's 27.2 release notes](https://developer.apple.com/documentation/macos-release-notes/macos-27_2-release-notes) | The test switch `EnablePasteboardPrivacyDeveloperPreview` "has been removed". They don't say whether the alert is now on or cancelled [read] |
| [Gancho's tests on 27.2.1, the same build as this Mac](https://github.com/johnny4young/gancho/pull/524) | Always allow, reads in 0.3 to 1.7 ms, no alert. Covers ad-hoc signed, development signed, sandboxed and not [read] |
| [Kopi's tests on 26.6.2 and 27.0.1](https://github.com/code-devanshu/kopi/blob/main/docs/spikes/0001-macos-pasteboard-access.md) | No alert by default. With the test switch on, 26.6.2 asked once per copy, and 27.0.1 hung [read] |
| [A Parallels forum post](https://forum.parallels.com/threads/problem-with-clipboard-macos-27.371175/) | A user claims apps are now restricted by default. No measurements, and it conflicts with Gancho's [read] |

I did not check the real pasteboard's state myself, because my brief limited me to its change number. To check it without reading any content, run:

`swift -e 'import AppKit; print(NSPasteboard.general.accessBehavior.rawValue)'`

It prints 2 for always allow. Run from a terminal, it probably reports the terminal's permission rather than an app's [assumed].

**Signing.** Both ad-hoc and properly signed apps worked in Gancho's tests. I had no signing certificate, so I tested only ad-hoc apps and bare binaries, on private pasteboards. A bare binary started from a terminal probably shares the terminal's permission [assumed]. Ship with a Developer ID and a fixed bundle ID, so a saved permission survives updates [assumed].

**If Apple turns it on**, Kopi's 26.6.2 results show what to expect [read]. `changeCount` and type names don't trigger the alert. Reading content does, once per copy. The alert's Allow button covers one copy only. An unanswered alert blocked the read for 60 s. Always Allow exists only in System Settings.

**The least intrusive flow:**

1. At start, the helper checks `accessBehavior`. If it is always allow, show nothing. This should be everyone today.
2. In any other state, don't read content in the background. Keep receiving clips, because the restriction covers reading [read]. Show a quiet "Can't read copies on this Mac" state in the popup. No notification, no window.
3. When the user clicks "Fix", explain the one step in a sentence, then do a single read. That triggers Apple's alert. The header says an app is listed in System Settings only after its first alert.
4. Open the settings page, `x-apple.systempreferences:com.apple.preference.security?Privacy_Pasteboard`. It [opened correctly on 27.2.1](https://github.com/johnny4young/gancho/pull/524) [read].
5. Check the state every second while that card is open, and close it once access is allowed.

Apple [prefers instructions in onboarding](https://github.com/feedback-assistant/reports/issues/655) over a direct link in its own alert. Apps with such a link have passed App Review [read].

The `detect` methods can say "this looks like a link" without an alert. They don't return the content we need, so they don't help a sync app.

### Markers

All of these are visible in the type names, before any content is read. Definitions are at [nspasteboard.org](http://nspasteboard.org) [read].

| Type name | Meaning | What we do |
|---|---|---|
| `org.nspasteboard.ConcealedType` | Password or secret | Don't send, by default |
| `org.nspasteboard.TransientType` | On the clipboard only briefly | Never send |
| `org.nspasteboard.AutoGeneratedType` | The user did not copy it | Never send |
| `com.agilebits.onepassword` | Older 1Password marker | Treat as concealed |
| `de.petermaurer.TransientPasteboardType`, `com.typeit4me.clipping`, `Pasteboard generator type` | Older transient markers | Never send |
| `org.nspasteboard.source` | Bundle ID of the source app | Use for app exclusions. Set it on our writes |
| `com.apple.is-remote-clipboard` | Came through Universal Clipboard | Don't read automatically |

**Source app.** There is no public way to ask who wrote the clipboard. Apple's own method is [private and needs an Apple entitlement](https://mjtsai.com/blog/2026/04/03/macos-26-4-paste-protection/) [read]. Use `org.nspasteboard.source` if present, otherwise the frontmost app when the change was noticed, as [Maccy does](https://github.com/p0deje/Maccy/blob/master/Maccy/Clipboard.swift) [read]. That is a guess, so use it for exclusions and never as a security guarantee.

**Universal Clipboard.** Reading such an item makes macOS fetch it from the other device. [TwinDesk caused exactly this](https://github.com/InukaAsith/TwinDesk/issues/211): it read each new item at once, and users saw "Pasting from Mac mini, connecting" and slow pastes. The fix was to check the marker and not read [read].

The networking report suggests an opt-in "Share iPhone copies with my other devices". Keep it off by default, warn that it can delay a paste, and run it in the helper with a time limit.

Write our own clips with the "current host only" option, so that macOS doesn't pass them to the user's other Apple devices and create a second route. This write option worked on a private pasteboard [measured]. The effect on Universal Clipboard is documented in the header but untested.

## 4. Linux

### Which desktops allow background access

Normal Wayland apps see the clipboard only while their window has focus. Data-control protocols lift that limit for clipboard managers.

| Desktop | `ext-data-control-v1` | `wlr-data-control` | Checked in |
|---|---|---|---|
| KDE Plasma 6.8.4 | Yes | Removed in 6.5 | KWin branches 6.4 to 6.8 |
| COSMIC 1.12 | Yes | Yes | [Source](https://github.com/pop-os/cosmic-comp/blob/master/src/state.rs). Refused to sandboxed apps |
| Hyprland 0.57 | Yes | Yes | Build file |
| Sway, niri, river, labwc | Yes | Not checked | [wayland.app](https://wayland.app/protocols/ext-data-control-v1) |
| GNOME (Mutter 51.2) | **No** | **No** | [Protocol list on main](https://gitlab.gnome.org/GNOME/mutter/-/blob/main/src/wayland/meta-wayland-versions.h) |
| Cinnamon (Muffin), Weston, Gamescope | No | Not checked | wayland.app |

All [read]. GNOME closed [the request for this](https://gitlab.gnome.org/GNOME/mutter/-/issues/524) within hours in 2019. A GNOME developer calls the restriction [intentional](https://discourse.gnome.org/t/how-to-intercept-clipboard-operations-on-linux-wayland-mutter-gnome/19315). Don't plan around it changing.

### Why a competitor stole focus on KDE

[TwinDesk's bug](https://github.com/InukaAsith/TwinDesk/issues/478) closed menus, the launcher and Alt+Tab, even with the computer idle [read]. The chain is:

1. TwinDesk ran `wl-paste` repeatedly.
2. `wl-paste` 2.2.1, from 2023, knows only the older `wlr` protocol.
3. KDE [removed that protocol](https://invent.kde.org/plasma/kwin/-/commit/764b7230be) in Plasma 6.5.
4. `wl-paste` then falls back to opening a tiny window to gain focus, because a focused window may read the clipboard.
5. Focus moves, so KDE closes any open menu. With stricter focus settings, [the tiny window appears in the taskbar](https://bugs.kde.org/show_bug.cgi?id=509277) instead.

Another project [measured the same thing](https://github.com/panxuc/fcitx5-wetypex/pull/28): six focus changes from the old tool, none after the fix [read]. [`wl-clipboard` 2.3.0](https://github.com/bugaevc/wl-clipboard/releases) added the new protocol in March 2026, but Ubuntu 26.04 users still reported 2.2.1.

We avoid it by speaking the protocol ourselves, over a connection that never creates a surface. A client without a surface cannot receive focus. If neither protocol exists and the desktop isn't GNOME, show "not supported on this desktop". Don't try tricks.

### GNOME on Wayland

| Option | Works without prompts | Problems |
|---|---|---|
| **XWayland, recommended for v1** | Yes | Needs XWayland. Some X11 transfer quirks |
| Shell extension, later option | Yes, after installing | Needs a logout on Wayland, and updates for each GNOME release [assumed] |
| Remote Desktop portal | No | See below |
| Taking focus briefly | Yes | Steals focus. Ruled out |

**XWayland.** Mutter's source copies the clipboard owner both ways, and I found [no check for a focused X11 window](https://gitlab.gnome.org/GNOME/mutter/-/blob/main/src/x11/meta-x11-selection.c) [read]. So a hidden X11 client should see every copy and be able to set the clipboard. CopyQ documents this as its fallback, and [warns of connection errors and missed copies](https://github.com/hluk/CopyQ/blob/master/docs/known-issues.rst) [read]. This is the biggest untested claim in this report, so try it on GNOME 50 and 51 first.

KDE is different. There, X11 apps can read a Wayland app's copy [only while an X11 window is focused](https://invent.kde.org/plasma/kwin/-/blob/master/src/xwayland/clipboard.cpp) [read]. Never use XWayland as the fallback on KDE.

**Extension.** An extension can listen for `owner-changed` and read in the background. CopyQ now ships one with its system packages. GNOME's store says an extension [must not share clipboard data with a third party without explicit user interaction](https://gjs.guide/extensions/review-guidelines/review-guidelines.html), so automatic sync may be refused there. Ship it in our own packages.

**Portal.** The [clipboard portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Clipboard.html) works only inside a remote desktop or input capture session. In GNOME's dialog, the Share button stays disabled until the user [shares a screen or allows remote control](https://gitlab.gnome.org/GNOME/xdg-desktop-portal-gnome/-/blob/main/src/remotedesktopdialog.c). The panel then shows a "Stop Screen Sharing" indicator for as long as it runs [read]. Asking for remote control of the computer to sync a clipboard is wrong for this app.

### Ownership

On Linux the clipboard is not stored centrally. The app that copied must stay running and send the data at each paste. This has three effects:

- Our daemon must keep each received clip in memory until something replaces it.
- If the daemon restarts, that clip disappears, unless a clipboard manager saved it. KDE's Klipper usually does [assumed]. GNOME [keeps text up to 4 MB and images up to 200 MB](https://gitlab.gnome.org/GNOME/mutter/-/blob/main/src/core/meta-clipboard-manager.c) [read]. On X11, ask the clipboard manager to save on exit (`SAVE_TARGETS`).
- **Every paste depends on our speed.** Hold all formats in memory. Serve each paste separately without blocking, so one stuck app cannot delay another.

`wl-clipboard-rs` fails that last point. It writes to a blocking pipe in its event loop, so [one app that stops reading holds up every later paste](https://github.com/YaLTeR/wl-clipboard-rs/blob/master/src/copy.rs) [read]. That is the main reason to write our own.

When reading, use a non-blocking pipe with the same 2 s limit. X11 also needs `INCR`, its method for sending large data in pieces.

Ignore the "primary selection", the text you highlight and paste with the middle button. Syncing it would send every highlight.

### Password hint

`x-kde-passwordManagerHint` with the value `secret` marks a password. Klipper [checks for it](https://invent.kde.org/plasma/plasma-workspace/-/blob/master/klipper/historymodel.cpp), and [KeePassXC sets it](https://github.com/keepassxreboot/keepassxc/blob/develop/src/gui/Clipboard.cpp) [read]. If the type is offered, read that small value first, before anything else. If it can't be read in time, treat the clip as secret.

## 5. Windows, later

- **Watching.** `AddClipboardFormatListener` posts `WM_CLIPBOARDUPDATE` on each change. [Microsoft recommends it](https://learn.microsoft.com/en-us/windows/win32/dataxchg/using-the-clipboard) [read]. Use a hidden message-only window on its own thread.
- **Contention.** Only one app can have the clipboard open. Chromium [tries five times, 5 ms apart](https://github.com/chromium/chromium/blob/main/ui/base/clipboard/clipboard_win.cc), and names Remote Desktop's `rdpclip.exe` as the usual cause [read]. Do the same, then back off to about 250 ms in total. Copy the bytes out and close at once. Never encode, hash or send while it is open, because that blocks other apps' pastes.
- **Owner window.** Pass a real window to `OpenClipboard`. With none, [`SetClipboardData` fails](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-openclipboard) after emptying [read].
- **No delayed rendering.** It would make another app's paste wait for us.

| [Format name](https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-formats) | When reading | When writing |
|---|---|---|
| `ExcludeClipboardContentFromMonitorProcessing` | Present: don't send | Set for secrets |
| `CanUploadToCloudClipboard` | Value 0: don't send | Always set to 0, to avoid a second route |
| `CanIncludeInClipboardHistory` | Value 0: treat as secret | Set to 0 for secrets only |

**Cloud Clipboard** syncs text, HTML and bitmaps [up to 4 MB](https://support.microsoft.com/en-us/windows/using-the-clipboard-30375039-ce71-9fe4-5b30-21b7aab6b13f) between PCs. If the user has it on, the same clip can arrive twice.

**Phone Link** copies text and images between some Android phones and the PC, and [resizes images above 1 MB](https://support.microsoft.com/en-us/topic/seamlessly-transfer-content-between-your-devices-8a0ead3c-2f15-1338-66ca-70cf4ae81fcb) [read]. A resized image matches no hash, so it looks like a new copy. Tell users to switch off one of the two for a phone they have paired with us.

## 6. Crates

Versions and licences come from crates.io today. Gaps come from reading the source, except where noted.

| Crate | Version | Licence | Verdict |
|---|---|---|---|
| `arboard` | 3.7.0 | MIT or Apache-2.0 | No watching. Images pass through raw pixels, so PNG bytes are lost. Can mark a clip as secret, but offers no way to check for it |
| `clipboard-rs` | 0.3.6 | MIT | Several formats at once. On macOS it polls on whichever thread you call it from. On Wayland it polls and re-reads the whole text each time. No secret markers |
| `wl-clipboard-rs` | 0.9.5 | MIT or Apache-2.0 | Good. Event-driven watching since 0.9.4, supports both protocols and secrets. Blocking paste, as above |
| `smithay-client-toolkit` | 0.21.1 | MIT | Made for apps with windows. Not needed [assumed] |
| `wayland-protocols`, `wayland-protocols-wlr` | 0.32.13, 0.3.12 | MIT | Use, with `wayland-client` |
| `x11rb` | 0.14.0 | MIT or Apache-2.0 | Use. Includes XFIXES |
| `objc2`, `objc2-app-kit` | 0.6.5, 0.3.2 | MIT; Zlib, Apache-2.0 or MIT | Use |
| `windows` | 0.101.0 | MIT or Apache-2.0 | Use |
| `clipboard-win` | 5.5.1 | BSL-1.0 | Has watching. A useful reference |

I built a small Rust program on `objc2-app-kit`. It wrote text, HTML, PNG and a private marker as one item with "current host only", and read the PNG back unchanged [measured]. The compiler also refuses to move `NSPasteboard` to another thread, which enforces our rule for free [measured]. The one missing binding was `releaseGlobally`, which only tests need, and it can be called by hand.

GPUI has its own clipboard code, and its crates are now Apache-2.0. It reads on the UI's main thread and does not look for secret markers, so use it only for paste inside our own window. Pasting in our popup can hang on a stuck owner like any other app.

### Trait design

Reading happens in two steps, so that policy runs before any content is touched. The backend owns its thread and reports through a channel.

```rust
/// Identifies one state of the system clipboard. Compare only for equality.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Generation(pub u64);

pub struct Snapshot {
    pub generation: Generation,
    pub formats: Vec<Format>,        // names only, nothing read yet
    pub flags: Flags,                // concealed, transient, auto_generated, apple_remote
    pub own_clip: Option<ClipId>,    // set if we wrote it
    pub source_app: Option<AppId>,   // best guess
}

pub enum Event {
    Changed(Snapshot),
    AccessChanged(Access),           // Allowed, NeedsUser, Denied, Unsupported(reason)
}

pub enum ReadError { Changed, TimedOut, TooLarge, Denied, Gone }
pub enum WriteOutcome { Written(Generation), Superseded }

pub trait Clipboard: Send + Sync {
    fn events(&self) -> Receiver<Event>;
    fn access(&self) -> Access;
    /// Reads only the named formats. Fails with Changed if the clipboard moved on.
    fn read(&self, at: Generation, want: &[Format], limits: Limits)
        -> Result<ClipData, ReadError>;
    /// Writes every format at once, all bytes ready. If `expected` no longer
    /// matches, the user copied something newer, so nothing is written.
    fn write(&self, clip: &ClipData, id: ClipId, expected: Option<Generation>)
        -> Result<WriteOutcome, WriteError>;
    fn set_activity(&self, activity: Activity); // Active, Paused
}
```

`read` and `write` block, so call them from a worker thread, never from the UI. `Limits` holds a size and a deadline.

macOS and X11 cannot make "check, then write" a single step, so a tiny race remains. On macOS, compare the number that `prepareForNewContents` returns with the expected number plus one. A bigger jump means someone copied in between.

**The fake backend** holds a clipboard in memory with a manual clock. Tests can make it:

- change the clipboard between the names and the data
- offer names first and data later
- take 3 s, or never answer
- rewrite a clip just after we write it
- set each marker, and refuse access

Run one shared set of tests against the fake and every real backend, so that the fake stays honest.

## 7. Formats

| Content | macOS | Linux | Windows | v1 |
|---|---|---|---|---|
| Plain text | `public.utf8-plain-text` | `text/plain;charset=utf-8`, `UTF8_STRING` | `CF_UNICODETEXT` | Yes |
| URL | `public.url` plus text | text | text | As text. Also set `public.url` on macOS |
| HTML | `public.html` | `text/html` | `HTML Format` | Yes, always with plain text |
| RTF | `public.rtf` | `text/rtf` | `Rich Text Format` | Yes, passed through, up to 1 MB |
| Image | `public.png`, else `public.tiff` | `image/png` | `PNG`, else `CF_DIBV5` | Yes, sent as PNG |
| Files | `public.file-url`, one item per file | `text/uri-list`, `x-special/gnome-copied-files` | `CF_HDROP` | No, v1.1 |

Other image types such as JPEG and GIF can follow later as they are, without converting.

**Files.** A copied file is only a path, which means nothing on another device. In v1, detect it and send nothing, not even the path as text. Finder copies usually include the file name as text and an icon as an image [assumed], so check for files first. In v1.1, download the files completely and then put their new paths on the clipboard. Fetching at paste time would freeze Finder.

**Text.** Use LF between devices, CRLF on the Windows clipboard, and leave text alone on macOS and Linux. Convert CRLF to LF before hashing. Keep trailing newlines and spaces. Windows needs a header with byte offsets around HTML. Remove it when reading and rebuild it when writing. Add `<meta charset="utf-8">` when writing HTML on macOS and Linux, because some apps guess the wrong encoding without it [assumed].

**Images.**

- If a PNG is present, send its bytes untouched. macOS returned a 4 MB PNG byte for byte [measured].
- Write only PNG on macOS. The system makes TIFF from it on demand, 41 ms for 3000 x 2000 pixels [measured].
- The reverse is not true. If an app offers only TIFF, macOS does not provide PNG [measured], so we encode it.
- Encode at most once per copy, on a worker thread, with a fast compression setting. Keep the result until the next copy.
- Check width and height before decoding. A small file can expand to gigabytes.
- Use the networking report's size limits. Read the size before copying the data, where the system allows it.

## 8. Preventing echoes

**Our own write.** Use two checks.

| System | Exact check | Backup |
|---|---|---|
| macOS | The change number we got when writing | Private type `<bundle id>.clip-id` holding the clip ID |
| Wayland | Our source is still active | Private MIME type with the clip ID |
| X11 | The owner in the event is our own window | Private target with the clip ID |
| Windows | Sequence number, and the owner is our window | Registered format with the clip ID |

The macOS check held up [measured]. Our write left the number at 1. Another process's write moved it to 2 and removed our marker. If another app took over halfway through, our remaining write failed and left its data intact.

**Another app rewrites the clip.** Clipboard managers, link cleaners and text tools read a clip and write back a changed one. Our marker disappears and the change looks like a new copy.

1. Hash the content after normalising line endings. If it equals the current clip, ignore it.
2. For images, compare the bytes first. If they differ but the size in pixels matches, compare the decoded pixels.
3. If the content really differs, send it. The user's tool did that on purpose.
4. Add a breaker. If a change follows our write within 1 s, three times in 10 s, stop sending automatically until the user next presses a key or clicks. This stops two rewriting tools on two devices from fighting forever.

Compare only with the current clip, as the networking report says. Otherwise copying A, B, then A again would fail.

**Receiving while the user copies.** Note the generation when a clip arrives and pass it to `write`. If the user copied something meanwhile, their copy wins. Leave the old clipboard in place while a large clip downloads.

## 9. Test plan

**On this Mac, without touching the real clipboard:**

- The macOS backend takes a pasteboard name. Tests use `pasteboardWithUniqueName` and release it afterwards. The real one is chosen in a single place, in the app's entry point.
- Add a CI check that fails if `generalPasteboard` appears anywhere else.
- Two daemons, two data folders and two private pasteboards give a full sync test on one Mac.
- A small "other app" program plays the difficult roles: slow owner, dead owner, stuck owner, clearing and writing 30 ms apart, rewriting our clip, setting each marker.
- Stress test: another process writes every 20 ms for 10 minutes while the helper reads. Expect no crash and no lost final clip.
- Measure delay, CPU and wakeups with `proc_pid_rusage`, and compare them with section 2.

**What private pasteboards cannot show.** They always allow access, and Universal Clipboard does not use them [assumed]. Test these by hand in a separate macOS user account or a virtual machine:

- access state and alerts, for signed and unsigned builds, after an update, and for the helper process
- Universal Clipboard markers, and "current host only"
- which markers 1Password, Bitwarden and Apple Passwords set

**Linux.** Run Sway without a display in CI for data-control, and `Xvfb` for X11. `wl-clipboard-rs` tests against [a fake compositor](https://github.com/YaLTeR/wl-clipboard-rs/tree/master/src/tests), which is a good model. Test KDE 6.8 and GNOME 50 and 51 in virtual machines. On KDE, keep a menu open during 100 synced clips and check that it stays open.

**Windows.** Give each test its own window station, which has its own clipboard [assumed]. Hold the clipboard open from another process to test retries.

## 10. Risks, most serious first

1. **GNOME relies on XWayland, which I did not test.** Try it in the first week. If it fails, the extension moves into v1.
2. **Apple may turn on clipboard alerts.** Then every Mac user needs one trip to System Settings. The flow in section 3 is ready for that. Recheck on each macOS release.
3. **The macOS helper is an extra part to maintain.** Confirm that it shares the app's permission. Without it, one badly behaved app can freeze ours for two minutes.
4. **Other sync tools overlap with ours.** Universal Clipboard, Cloud Clipboard and Phone Link can deliver the same clip twice, and Phone Link changes it.
5. **Secrets without markers will sync.** Markers are voluntary. Add per-app exclusions and an easy pause.
6. **Linux behaviour comes from reading source code.** Mutter, KWin and COSMIC may behave differently in practice.
