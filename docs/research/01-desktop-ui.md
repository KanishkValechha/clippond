# Desktop app shell and UI

Research date: 25 December 2026. Scope: the macOS, Linux and later Windows app shell. Clipboard access, networking and Android are in the other reports.

Each claim carries one of three labels.

- **[measured]** I built it or ran it on this Mac (Apple silicon, macOS 27.2, Xcode 27.3, Rust 1.100.1).
- **[read]** I read it in source code, an issue or official docs. I did not run it.
- **[assumed]** My judgement or general knowledge. Check it before relying on it.

Nothing here was run on Linux or Windows.

## 1. Recommendation

Use GPUI 0.3.0 from crates.io, with the `tray-icon` crate for the tray icon. Put all sync logic in a separate Rust crate that does not know GPUI exists.

GPUI is a sound choice for this app, not a perfect one. In my test it opened a warm popup in tens of milliseconds, used about as much memory as a SwiftUI version, and used no measurable CPU when idle.

**What argues against GPUI.** If macOS polish were the only goal, SwiftUI would win. Its popover, materials, VoiceOver support and keyboard behaviour come from the system. In GPUI we build and test those ourselves. GPUI's open bugs also cluster around what we need, which is small tray popups on Linux and screen reader focus. I still pick GPUI because one UI covers three systems, so each hour of polish pays off everywhere, and the performance I measured is on par.

**When to change course.** Build the popup and QR screen first and test them against the budgets in section 2. If the first popup still takes over 150 ms after pre-warming, or a VoiceOver user cannot finish pairing, replace the macOS UI with SwiftUI over the same Rust core. The crate split in section 6 keeps that swap cheap.

## 2. Measurements and budgets

### What I measured

I built two throwaway menu bar apps. Each had a status icon and a 320 x 380 popup that draws a QR code. One used GPUI 0.3.0 with `tray-icon` 0.29.0, the other SwiftUI in an `NSPopover`. Each ran once, for four open and close cycles.

| | GPUI + tray-icon | SwiftUI + NSPopover |
|---|---|---|
| Executable size, stripped release build for GPUI | 6.3 MB | 96 KB, uses system frameworks |
| Clean build time | 78 s | 2.5 s |
| Process start to tray ready, very first launch | 1.22 s | 0.84 s |
| First popup | 0.73 s | 0.25 s |
| Later popups | 13, 21 and 46 ms | 30, 46 and 22 ms |
| Memory footprint before any popup | 12 MB | 11 MB |
| Footprint with popup open | 29 MB, one early sample at 63 MB | 26 to 28 MB |
| Footprint 30 s after the last popup closed | 22 MB | 27 MB |
| Idle CPU over a 5 s sample | 0.0%, 0 wakeups | 0.0%, 0 wakeups |

How far to trust these numbers:

- It is one run each, so treat small differences as noise.
- The popup times are not the same measurement. For GPUI it is the time until `open_window` returned. For SwiftUI it is the time until `show()` returned. Neither is time until pixels reach the screen.
- Start times are for a freshly built, never launched binary, which macOS checks on first run. I did not measure a normal second launch.
- A script opened the popups. I did not test real mouse clicks on the icon.
- I stopped opening windows partway through at the owner's request, so pre-warming, real clicks, multiple displays, animation smoothness and VoiceOver are untested.

GPUI's 0.73 s first popup is the main performance problem. It happens once per launch, probably from loading fonts and setting up Metal **[assumed]**. The fix to try first is to create the popup hidden (`WindowOptions { show: false, .. }`) just after launch, then show it on click. GPUI's `activate` does order a hidden window to the front **[read]**.

### Budgets

These are proposed targets, to be checked in a release build.

| | Target | Fail above |
|---|---|---|
| Click to first popup frame, warm | 50 ms | 100 ms |
| Click to first popup frame, first time after launch | 100 ms | 150 ms |
| Launch to tray icon visible, not the first ever run | 400 ms | 800 ms |
| Idle footprint on macOS, no window open | 30 MB | 45 MB |
| Footprint with popup open on macOS | 45 MB | 70 MB |
| Idle footprint on Linux, UI process closed | 25 MB | 40 MB |
| Idle CPU from the UI, no window open | 0.0% and no timers | 0.1% |
| Popup animation | 120 ms fade, none with Reduce Motion | any dropped frame at 60 Hz |

The clipboard watcher will need its own CPU budget, because macOS may require polling. That is in another report's scope.

## 3. Options compared

| | GPUI 0.3.0 | SwiftUI + GTK4 shells | Tauri 2.13.1 | Slint 1.19.1 | iced 0.14.0 |
|---|---|---|---|---|---|
| Native feel | Custom-drawn, we polish it | Best on each system | Web page in a window | Custom-drawn | Custom-drawn |
| Popup speed | 13 to 46 ms warm [measured] | 22 to 46 ms warm on macOS [measured] | Not measured | Not measured | Not measured |
| Idle memory | 22 MB on macOS [measured], about 83 MB reported on Linux after a window closes [read] | 27 MB on macOS [measured] | Blog figures range from 20 to 159 MB [read] | Not measured | Not measured |
| Accessibility | AccessKit on all three systems, with open bugs [read] | Built in | From the system web view | AccessKit [read] | README does not mention it [read] |
| Tray | No, add `tray-icon` | Native on macOS, StatusNotifierItem on Linux | Built in | Built in since 1.17 [read] | No |
| Licence | Apache-2.0 | System on macOS, MIT Rust bindings on Linux | MIT or Apache-2.0 | GPLv3, royalty-free or paid | MIT |
| UI codebases | 1 | 2, then 3 with Windows | 1 | 1 | 1 |

**Native shells** are the only option I would call better on polish. The cost is a separate UI per system, plus a bridge from Swift to Rust. If the Android app already uses UniFFI bindings, part of that bridge exists.

**Tauri** is the quickest to build, but it runs web view processes beside the app. One developer counted four processes and about 159 MB idle on macOS. That conflicts with the small-and-fast goal.

**Slint** is the closest rival to GPUI here. Its [`SystemTrayIcon`](https://docs.slint.dev/latest/docs/slint/reference/window/systemtrayicon/) reports left clicks, but the docs show no way to get the icon's position, which we need to place the popup. Its [licence choices](https://slint.dev/pricing) are also more awkward for a permissively licensed project.

**iced** calls itself [experimental](https://github.com/iced-rs/iced) and would leave us to add the tray and accessibility.

GPUI has real users. Zed ships on it, and Discord's CTO has said its new desktop client [uses GPUI](https://infoq.com/news/2026/11/discord-rust-rewrite-gpui-zed). GPUI is also [pre-1.0](https://github.com/zed-industries/gpui) and says releases can break the API. The main branch gained 384 commits in the 15 days after 0.3.0 **[measured]**.

## 4. Depending on GPUI

GPUI moved out of the Zed repo into [zed-industries/gpui](https://github.com/zed-industries/gpui). Version 0.3.0 reached crates.io on 9 December 2026 together with `gpui_platform`, so a git dependency is no longer needed. The local Zed checkout (`6593c5fc`) still pins a git rev of the new repo, `66c3bc717f3930b216031296cecaadd5b5f78767`.

These lines pass `cargo check` on this Mac **[measured]**:

```toml
[dependencies]
gpui = { version = "=0.3.0", default-features = false }
gpui_platform = { version = "=0.3.0", default-features = false, features = ["font-kit", "wayland", "x11"] }
gpui-component = "=1.1.0"
qrcode = { version = "0.15.0", default-features = false }
auto-launch = "0.6.1"

[target.'cfg(any(target_os = "macos", target_os = "windows"))'.dependencies]
tray-icon = { version = "0.29.0", default-features = false }

[target.'cfg(target_os = "linux")'.dependencies]
tray-icon = { version = "0.29.0", default-features = false, features = ["ksni"] }
```

Rules that will save time:

- Upgrade `gpui`, `gpui_platform` and `gpui-component` together. Two copies of `gpui` give two incompatible sets of types. The next GPUI release will make Cargo reject that outright.
- Leave out `font-kit` and text on macOS takes up space but does not appear.
- Leave out both `wayland` and `x11` and no window opens on Linux.
- If we hit a bug that main has fixed, pin all GPUI crates to one git rev. `gpui-component` would then need a matching `[patch.crates-io]`. Main as I read it was `cdd4e3f8a47e338e8a0f0142f8072668e9612cc6`.

**Toolchain.** GPUI tracks the latest stable Rust and promises no older version. Its repo pins 1.100.0. macOS needs full Xcode with the Metal tools, or the `runtime_shaders` feature. Ubuntu needs `build-essential pkg-config libfontconfig-dev libwayland-dev libxkbcommon-dev libxcb1-dev libxkbcommon-x11-dev libvulkan1`. Windows needs the MSVC build tools and the Windows SDK. See the [install guide](https://gpui.rs/docs/installation/).

**gpui-component** is worth using. It supplies buttons, switches, inputs and accessible labels that we would otherwise write. Version 1.1.0 depends on `gpui =0.3.0` exactly, and a small app with its Button and Switch compiled **[measured]**. That app was 9.1 MB with 365 crates, against 6.3 MB and 277 crates without it. It did not pull in the optional tree-sitter languages.

### Licences

| Crate | Licence |
|---|---|
| `gpui`, `gpui_platform` and the other `gpui_*` 0.3.0 crates | Apache-2.0 |
| `gpui-component` 1.1.0 and its helper crates | Apache-2.0 |
| `tray-icon` 0.29.0, `muda` 0.22.3, `qrcode` 0.15.0 | MIT or Apache-2.0 |
| `ksni` 0.3.9, Linux only | Unlicense |
| `auto-launch` 0.6.1 | MIT |

I scanned the macOS dependency tree without `gpui-component` and found no GPL-only crate **[measured]**. Two small crates are MPL-2.0. A tree that includes Linux also has crates offering GPL or LGPL as one choice among permissive ones.

**Do not copy code from Cap or Zed.** Cap's `apps/desktop-gpui` is AGPL-3.0, and much of the Zed editor is GPL. Reading them for ideas is fine. GPUI's own repo is Apache-2.0.

## 5. Tray, popup and app lifecycle

### Tray icon

GPUI has no tray support. I searched 0.3.0 and main and found none, and Cap says the same in its source. Cap calls AppKit directly on macOS, uses `tray-icon` on Windows and its own D-Bus code on Linux.

`tray-icon` works with GPUI's event loop on macOS without changes **[measured]**. The pattern:

1. Create the icon inside GPUI's `run` callback, on the main thread, and keep it alive.
2. In `TrayIconEvent::set_event_handler`, only send the event into a channel.
3. Read the channel in a `cx.spawn` task and open windows there.

Never touch GPUI state inside the tray callback. AppKit can run it in the middle of another GPUI update. Cap documents the same rule.

### No Dock icon

Set `LSUIElement` to true in `Info.plist` and start the app like this:

```rust
gpui_platform::application()
    .with_windowing(WindowingRequest::Headless) // macOS only
    .with_quit_mode(QuitMode::Explicit)
```

On macOS, `Headless` means "no Dock icon" and windows still open **[measured]**. macOS reported the test app as a `UIElement`, and the front app stayed in front while the popup had keyboard focus. The plist setting alone is not enough, because GPUI sets the policy itself at launch and defaults to a Dock icon **[read]**.

Put that line behind `cfg(target_os = "macos")`. On Linux, `Headless` means no display at all. Set `QuitMode::Explicit` everywhere, because Linux and Windows otherwise quit when the last window closes.

### Popup under the icon

Use `WindowKind::PopUp` with no title bar. The icon's rectangle from `tray-icon` is in physical pixels, so divide by the scale factor. My test popup landed centred 4 points below the icon **[measured]**. Close it when `observe_window_activation` reports that it lost focus.

Traps to handle:

- **Reopening by accident.** Clicking the icon while the popup is open first closes it through focus loss, then the same click opens it again. Remember the close time and ignore a click that follows at once.
- **Second displays.** GPUI places windows relative to a display, and its macOS display object always reports origin 0,0 **[read]**. Get the real screen from the status item through AppKit.
- **VoiceOver.** With no menu shown on left click, `tray-icon` ignores a VoiceOver press on the icon **[read]**. Set our own action on the button through `ns_status_item()`.
- **Transparent windows.** GPUI has an [open bug](https://github.com/zed-industries/gpui/issues/172) that tints them, and Cap ships a GPUI fork partly over transparent window blending. Start with an opaque or `Blurred` background.

### Polish checklist

- Fade the popup in over about 120 ms, and skip it when Reduce Motion is on.
- Follow the system light or dark mode and accent colour.
- Escape closes the popup, Tab moves through every control, Return activates, and Cmd+comma opens settings.
- Give each control a stable ID, a role and a label. GPUI exposes nothing to screen readers without them.
- Show pairing as a short code as well as a QR image, so it works without a camera or sight.
- Test with VoiceOver and Full Keyboard Access. GPUI has open issues on [reported focus on macOS](https://github.com/zed-industries/gpui/issues/201), [Full Keyboard Access](https://github.com/zed-industries/gpui/issues/50) and [screen reader correctness](https://github.com/zed-industries/gpui/issues/679).

### Start at login and single instance

`auto-launch` 0.6.1 covers macOS, Linux and Windows. On macOS choose its `SMAppService` mode, which needs macOS 13 and shows the app in System Settings. I did not test whether that works with an ad-hoc signature. Its LaunchAgent mode is the fallback. On Windows choose `CurrentUser`, because the default tries a system-wide entry first. Read the state from the system each time instead of storing our own copy, as Cap does.

For single instance, hold a file lock and listen on a local socket, or a named pipe on Windows. A second launch sends "show" and exits. The same socket serves the command-line tool. The `single-instance` crate dates from 2021 and cannot pass that message **[read]**.

### Linux

- **Tray.** The `ksni` feature talks to the desktop over D-Bus and brings in no GTK **[measured from the dependency tree]**. KDE Plasma, Ubuntu's GNOME and waybar show such icons.
- **Plain GNOME has no tray** without the [AppIndicator extension](https://extensions.gnome.org/extension/615/appindicator-support/). The app must work without one, so launching it again opens the window.
- **Popup position.** Normal Wayland windows cannot choose their position in any toolkit. GPUI offers `WindowKind::LayerShell` for desktops that support it, which GNOME does not **[assumed]**. Use a small normal window on GNOME.
- **X11.** GPUI popups [cannot take focus](https://github.com/zed-industries/gpui/issues/173) and [ignore the requested position](https://github.com/zed-industries/gpui/issues/153). Use a normal window there too.
- **Memory.** One developer measured about 83 MB still held [after all windows closed](https://github.com/zed-industries/gpui/issues/375). Section 6 deals with this.
- **D-Bus crash.** Cap patches `accesskit_unix` 0.21.1 because it can panic when the accessibility service cannot start. GPUI main has moved to a newer AccessKit.

### Windows, later

`tray-icon` supports Windows, and the popup should open above the taskbar. Keep one GPUI `Application` for the life of the process, because each new one [leaks memory and threads](https://github.com/zed-industries/gpui/issues/515). Main has many Windows fixes made after 0.3.0, so wait for the next release before starting this port.

## 6. Process design

Split the code into crates, and let the process layout differ by system.

| Crate | Contents | Uses GPUI |
|---|---|---|
| `clipsync-core` | Sync engine, pairing, settings, typed commands and events | No |
| `clipsync` | Command line and headless daemon, with a local control socket | No |
| `clipsync-desktop` | Tray, popup, settings and pairing screens | Yes |

The UI only sends commands such as `StartPairing` and receives events such as `DevicePaired`. Make both serialisable from day one, so they can travel in memory or over the socket.

- **macOS and Windows use one process.** The engine runs inside the desktop app. The popup stays warm, and macOS sees one app when it asks for permissions.
- **Linux uses two.** The daemon owns sync and the tray icon, and starts the UI process when needed. Closing the UI returns the graphics memory. The cost is a slower popup, so keep the UI process alive for about a minute after closing. Measure this on real Linux hardware before settling on it.

Testing without a UI works at three levels. Core tests run two engines in one process. End-to-end tests run two `clipsync` daemons with separate data folders and drive them through the socket. UI tests use GPUI's [`TestAppContext`](https://gpui.rs/docs/concepts/testing/), which opens no real window.

## 7. First run

The goal is three actions, with no account and no welcome tour.

1. **Open the app.** The tray icon appears and the popup opens by itself, showing a QR code, a short code and the line "Scan with Clip Sync on your phone".
2. **Scan it.** The phone connects. For a second computer, pick it from a list of nearby devices and check that both screens show the same code.
3. **Copy something.** The popup says "Paired with Pixel. Copy something on either device." When the first item arrives, it shows a tick.

Details that keep it short:

- Ask for a system permission only when a step needs it, with one sentence above the prompt saying why.
- Offer "Open at login" as a switch on the success screen, not as a separate step.
- Name the device from the system name and let people change it later in settings.
- Generate the QR code locally and expire it after a few minutes. The pairing report owns what goes in it.
- If no tray exists, use a normal window and say how to reopen it.

After that, the popup shows paired devices, the last item synced and a pause switch. A right-click menu has Pair, Pause, Settings and Quit.

## 8. Packaging

### macOS without a paid Apple account

Write a short script instead of adding a bundling tool. It builds the release binary, creates `Clip Sync.app/Contents/{MacOS,Resources}`, writes `Info.plist` and signs the bundle. I did this for the test binary with `codesign --force --sign -`, and it passed `codesign --verify --strict` **[measured]**.

**Ad-hoc signing causes repeat permission prompts.** I signed two slightly different builds, and each was identified only by its own hash **[measured]**. macOS is therefore likely to treat every rebuild as a new app and ask for permissions again **[assumed]**. For development, create one self-signed code signing certificate in Keychain Access and reuse it. This Mac has no signing identity today.

**Downloads will be blocked at first.** Gatekeeper rejected both test bundles **[measured]**. A user must try to open the app, then go to [System Settings, Privacy & Security, Open Anyway](https://support.apple.com/en-us/102445). An app built on the same Mac avoids this, because it has no quarantine flag **[assumed]**.

Homebrew does not solve it. It said it would [disable casks that fail Gatekeeper](https://brew.sh/2025/11/12/homebrew-5.0.0) in its main repository in September 2026. For a smooth public release, plan on the paid Apple Developer Program and notarisation.

### Linux and Windows

All of this is **[assumed]** and needs testing.

- **Linux.** Start with `.deb`, `.rpm` and an AUR package. Add AppImage for other systems. Leave Flatpak until last, because its sandbox restricts tray, login start and clipboard access.
- **Windows.** Use a per-user installer that needs no admin rights. Unsigned installers trigger SmartScreen warnings.
- **Tools.** `cargo-packager` 0.11.8 covers these formats but last released in November 2025. `cargo-bundle` 0.12.0 is newer.

## 9. Risks

| Risk | What to do |
|---|---|
| The first popup is slow | Pre-warm it, and test this first |
| Screen reader and keyboard bugs in GPUI | Test pairing with VoiceOver in the first milestone, and send fixes upstream |
| Linux popups behave differently on each desktop | Use a normal window on GNOME and X11 |
| Linux memory after a window closes | Run the UI as a separate process |
| GPUI's API changes between releases | Pin exact versions and upgrade on purpose |
| macOS blocks unsigned downloads | Budget for an Apple Developer account before public release |

## 10. Still to test

1. First popup time with a pre-warmed hidden window.
2. Real clicks on the icon, including the reopen trap and a second display.
3. A normal second launch of the app.
4. VoiceOver and Full Keyboard Access through the whole pairing flow.
5. Everything on Linux, starting with GNOME on Wayland and KDE Plasma.
6. `SMAppService` login start with ad-hoc and self-signed builds.

## Local sources read

- `/Users/valecis/Projects/open-source/zed/Cargo.toml`
- `/Users/valecis/Projects/open-source/Cap/apps/desktop-gpui` at `5d41954b`, mainly `Cargo.toml`, `src/tray.rs`, `src/tray/linux.rs`, `src/tray/windows.rs`, `src/single_instance.rs` and `src/login_item.rs`
- Published sources of `gpui` 0.3.0, `gpui_platform_macos` 0.3.0 and `tray-icon` 0.29.0
