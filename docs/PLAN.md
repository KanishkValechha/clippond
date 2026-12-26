# Clippond build plan

Written 25 December 2026 from the four reports in [research](research/). Where this plan and a report disagree, follow this plan. Numbers marked "target" have not been measured. What changed while building is listed under [Changes made while building](#changes-made-while-building).

## What we are building

Copy on one device, paste on another, on macOS, Linux and Android, with Windows later. It should feel like Apple's Universal Clipboard.

What the owner asked for:

- The best user experience and performance. These decide every trade-off.
- No server or relay of ours, because it would cost too much. LAN and Tailscale come first.
- Rust, with GPUI if it holds up.
- No login screen. Users of the existing apps complain about that, and about apps that say "connected" when sync is dead.

## Decisions

| Area | Decision | Source |
|---|---|---|
| Core | Rust library with no UI code, shared by every platform | 01, 02 |
| Desktop UI | GPUI 0.3.0 with our own menu bar item and controls, with a checkpoint in milestone 3 | 01 |
| Fallback UI on macOS | SwiftUI over the same core, only if GPUI fails the checkpoint | 01 |
| Transport | TLS 1.3 over TCP with `rustls`, both sides pinned by device key. A second connection carries images | 03 |
| Finding devices | mDNS on the LAN. Paired devices also share all their addresses, including Tailscale ones | 03 |
| Across networks | Tailscale, or any VPN that gives devices an address. iroh later, off by default and experimental | 03 |
| Pairing | Phone scans one QR code. Computers use a six-digit code through SPAKE2. No accounts | 03 |
| macOS clipboard | Poll `changeCount` from a small helper process, on its main thread | 04 |
| Linux clipboard | `ext-data-control-v1`, then `wlr-data-control`. XFIXES on X11 and GNOME | 04 |
| Android | Kotlin and Compose with the Rust core through UniFFI. One tap to send. Automatic sending may follow | 02 |
| v1 formats | Plain text, URLs as text, HTML, RTF and PNG. Files later | 04 |

### Conflicts between the reports, settled

1. **Processes on macOS.** The UI report wants one process and the clipboard report adds a helper. Use both ideas: the engine runs inside the app, and one child process from the same bundle touches the pasteboard. A stuck source app blocked a read for 120 seconds in testing, and only killing the process ends that.
2. **Polling speed.** The networking report suggests trying 50 ms. Start at 100 ms while the user is active, as the clipboard report measured, and slow down when idle. Go to 50 ms only if the text target is missed.
3. **Apple's Universal Clipboard.** Never read a clip marked `com.apple.is-remote-clipboard`, and write ours as "current host only". Sharing iPhone copies is a later opt-in.

### Changes made while building

Each one follows something measured or read in the source. [DESIGN.md](DESIGN.md) describes the result.

| Planned | Built | Why |
|---|---|---|
| `mdns-sd` for finding devices | A small module of our own on `simple-dns` | The library joins multicast on every interface, keeps an unbounded cache and wakes every 5 seconds |
| `tray-icon` | Our own `NSStatusItem` | The library's view covers the button, so VoiceOver can't press it, and it gives the icon's place on one screen only |
| A ready-made control library for GPUI | A few controls of our own | GPUI's clipboard, and so any text field built on it, always uses the real clipboard, which tests must not touch |
| Device key in the Keychain | Key in a file only the user can read | An ad-hoc signed app counts as a new app after each build, so macOS would ask for the Keychain password again. Revisit with a fixed signing identity |
| Idle ping every 5 seconds on a desktop | Every 3 seconds | With 2 seconds to answer, 5 would miss the target of 5 seconds for a dead peer |
| Growing waits between reconnect attempts | A fresh attempt every second for about 30 seconds after a loss, then waits of up to 10 seconds | With growing waits, a silent cut took up to 2.3 seconds to recover. On battery the old waits stay |
| One polling speed while active | 25 ms for a moment after a click or Command key, then 100 ms, 250 ms and 1 s | A fixed 100 ms sits right at the 120 ms target. Bursts bring it to about 45 ms for almost no CPU |

## Code layout

| Crate | Contents | Uses GPUI |
|---|---|---|
| `clippond-core` | Protocol, transport, pairing, device list, sync engine, commands and events | No |
| `clippond-clipboard` | The clipboard trait, a fake backend and one backend per system | No |
| `clippond` | Command line and headless daemon with a local control socket | No |
| `clippond-desktop` | Tray icon, popup, settings and pairing screens | Yes |
| `clippond-android` | What the Kotlin app in `android/` sees of the core | No |

[AGENTS.md](../AGENTS.md) has the folder map and the conventions.

The clipboard trait is in section 6 of [04-clipboard](research/04-clipboard.md). The protocol is in section 6 of [03-networking](research/03-networking.md).

**Licences.** Cap's GPUI app is AGPL and much of the Zed editor is GPL. Read them for ideas, but never copy their code. Clippond itself is under the [MIT licence](../LICENSE).

## Targets

| | Target | Fail above |
|---|---|---|
| App overhead for text between two local instances | 99% under 5 ms | 10 ms |
| Copy to arrival for text, macOS clipboard, one Mac | 95% under 120 ms | 180 ms |
| 2 MB image on loopback | 95% under 50 ms | 100 ms |
| Popup, warm | 50 ms | 100 ms |
| Popup, first after launch | 100 ms | 150 ms |
| Launch to tray icon | 400 ms | 800 ms |
| App memory, no window open | 30 MB | 45 MB |
| Clipboard helper memory | 3 MB | 10 MB |
| Clipboard CPU while the user is active | 0.12% of a core | 0.3% |
| Dead peer noticed while sending | 1.5 s | 2 s |
| Dead peer noticed while idle on a desktop | 5 s | 7 s |
| Reconnect once a peer is back | 1 s | 2 s |

Popup time means until the first frame is on screen, not until the open call returns. Measure release builds on a quiet machine and record the load average beside the results.

## Milestones for macOS

Finish and test each one before starting the next.

### 1. Sync engine, no UI

- Workspace, transport, device keys, message format, one supervisor per peer, heartbeats and reconnecting.
- Fake clipboard, and `--profile`, `--port`, `--peer` and `--fake-clipboard` options.
- A small proxy that can delay, drop, freeze or cut traffic.
- Loop prevention, ordering, confirmations and the five-minute limit on stale clips.

**Done when** the tests in section 9 of the networking report pass between local instances. That includes the frozen peer, crash and return, 1,000 failed dials, three-device loop and wrong key tests.

### 2. macOS clipboard

- The helper process, adaptive polling, settling after a change, privacy markers and a 2 second read limit.
- The trait's shared test suite, run against both the fake and the macOS backend.

**Done when** two daemons sync through two private pasteboards, a stuck source app does not freeze anything, and ten minutes of rapid writes cause no crash.

### 3. GPUI checkpoint

- Tray icon, no Dock icon, and a popup created hidden at launch so the first open is fast.
- The QR pairing screen, because it is the first thing anyone sees.

**Checkpoint.** Measure the popup against the targets, and go through pairing with the keyboard and VoiceOver. If the first popup still takes over 150 ms, or VoiceOver cannot finish pairing, stop and show the owner the results before moving to SwiftUI.

### 4. The app

- First run in three steps: open, pair, copy something. No login and no tour.
- Device list with honest states: Connected, Checking, Reconnecting, Asleep, Not reachable. Show when each device last answered.
- "Received by MacBook" only after that device confirms it.
- QR and six-digit pairing, remove device, pause, settings, open at login and single instance.
- mDNS, address sharing, and automatic switching between LAN and Tailscale.

### 5. Package and final test

- A script that builds and ad-hoc signs `Clippond.app`.
- Every test again on the release build, with results written to `docs/test-results-macos.md`. Include what failed and what was not tested.

## After macOS

1. **Android app.** Built, with one tap to send. What it still needs is a day and a night on a real phone: [samsung-checks.md](samsung-checks.md).
2. **Linux.** Run the core there early. Try GNOME through XWayland in the first week, because it is the biggest untested Linux assumption.
3. **Automatic sending on Android.** Android lets no ordinary app read the clipboard in the background, so this needs a design of our own, made from scratch.
4. **Windows.**

## Main risks

1. Samsung's battery saving may stop the Android app in the background.
2. GPUI's slow first popup, 0.73 s without pre-warming, and its open accessibility bugs.
3. Apple may start asking permission each time an app reads the clipboard.
4. `spake2` has never been audited. Keep pairing code small and have it reviewed before a public release.
5. Smooth downloads on macOS need a paid Apple Developer account.
6. Nothing has been measured between two real devices.
