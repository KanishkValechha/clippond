# Test results on macOS

Results for the release build of `dist/Clip Sync.app`, tested on 26 December 2026. All 522 automated tests passed. Two numbers missed their target in the [plan](PLAN.md#targets) but stayed within its "fail above" limit: the popup opens in 81 ms once warm (target 50), and the clipboard helper uses 3.7 to 5.9 MB (target 3). **On battery two limits are exceeded, by design,** because the app then uses the network less: a device that vanishes while idle can show as connected for up to 17 s, and reconnecting after a silent cut can take over 2 s.

Nothing has been tested between two real devices, and the real clipboard was never touched. [What was not tested](#what-was-not-tested) lists the rest.

| | |
|---|---|
| Mac | MacBook Air with M5 (`Mac17,3`), 10 cores, 16 GB, macOS 27.2.1 |
| App | SHA-256 `be2c181da179…`, helper `5b9231bf5931…`, built from commit `e11953c` |
| Power | On battery for the popup times and the one-hour runs, otherwise on the charger |
| Load | One-minute load average, given beside each group. The owner was using the Mac |

## Against the targets

| | Measured | Target | Fail above | |
|---|---|---|---|---|
| App overhead for text, 99% under | 0.14 ms back to back, 0.32 ms at 10 ms apart | 5 ms | 10 ms | met |
| Copy to arrival for text, 95% under | 118 ms looking every 100 ms, 45 ms in the burst after a click or Command key | 120 ms | 180 ms | met |
| 2 MB image on loopback, 95% under | 4.7 ms | 50 ms | 100 ms | met |
| Popup, warm | 81 ms median, 96 ms worst | 50 ms | 100 ms | **missed** |
| Popup, first after launch | 81 ms median, 87 ms worst | 100 ms | 150 ms | met |
| Launch to menu bar icon | 138 ms median, 145 ms worst | 400 ms | 800 ms | met |
| App memory, no window open | 8.9 MB with two devices, 9.3 MB after five 10 MB images | 30 MB | 45 MB | met |
| Clipboard helper memory | 3.7 MB watching, 4.6 MB after 2,000 clips, 5.9 MB in the running app | 3 MB | 10 MB | **missed** |
| Clipboard CPU while the user is active | 0.081% of a core | 0.12% | 0.3% | met |
| Dead peer noticed while sending | 0.6 s | 1.5 s | 2 s | met |
| Dead peer noticed while idle | 2.6 s, up to 17 s on battery | 5 s | 7 s | met, **except on battery** |
| Reconnect once a peer is back | 42 ms after a crash, 0.85 s after a silent cut, over 2 s after one on battery | 1 s | 2 s | met, **except on battery** |

These are from the shipped build, with two exceptions. The 5.9 MB is from an earlier build. The three times for the popup and the icon are from the build just before the source was split into smaller files, because the screen was locked when the final one was ready. Load was 2.3 to 6.6 for the automated tests and 4.2 to 4.6 for the popup.

**The popup.** Most of the time is spent waiting for the display, so it depends on the refresh rate. The times above are from the built-in 60 Hz display, from 4 launches with 6 openings each, while another app used about 1.5 cores. From the click until macOS has the picture takes 10 ms, on that build and on the final one. In quieter runs on earlier builds a warm opening took 73 ms at 60 Hz and 44 to 46 ms on a 180 Hz display. No frame came late.

**The helper's memory.** About 2.4 MB of it is data macOS loads into any process that asks about clipboard types.

**On battery or in Low Power Mode** the app asks an idle device for a sign of life every 15 seconds instead of 3, and waits longer between attempts to reconnect. Sending something still shows a dead device within the usual time. The tests ignore the battery, so that they don't depend on a charger. The two battery figures therefore follow from the settings and from an earlier build with the same waits (up to 2.3 s), not from a measurement of this one.

## More measurements

| | Measured |
|---|---|
| 10 MB image on loopback, 95% under | 15 ms |
| Text sent during a 10 MB image at 50 Mbit/s, 95% under | 7.0 ms |
| Picture through the macOS clipboard, 3 MB and 9 MB as PNG, median | 100 ms and 195 ms. The second was between 124 and 195 ms over four runs, about 60 ms of it for the conversion |
| LAN breaks during a clip: arrived over the second path, broken and silent | 27 ms and 350 ms |
| A copy sent to a device whose own app is stuck | 1.7 s, without that device showing as gone |
| Three devices, slowest delivery out of 286 random copies | 23 ms |
| Idle with two devices | 0.03% of a core, 6.1 wakeups a second |
| Quit, normally and with a frozen device | 0.12 s and 0.53 s |
| Copy after 20 minutes without touching the Mac (earlier build) | 420 ms median, 936 ms worst |

## What ran

`scripts/test-macos.sh` ran every part in one go. It takes about nine minutes.

| Part | Result | Load before and after |
|---|---|---|
| Build, sign and check the bundle | ok | 7.9, 6.6 |
| Clippy, warnings as errors | ok | 6.6, 6.6 |
| Unit and headless interface tests | 511 passed, 0 failed | 6.6, 5.5 |
| The app driven through macOS accessibility | 11 passed, 0 failed | 5.5, 4.3 |
| Cost of watching the clipboard | ok | 4.3, 2.3 |
| Random simulated people and networks | 149 stories, 0 wrong | 2.3, 2.6 |
| Whole processes against each other | all scenarios ok | 2.6, 2.7 |

Eighteen tests are marked "ignored" in the unit run. They are helpers of other tests, benchmarks, the screenshot maker and tests that have to run alone.

**Long runs**

| Test | Result | Load before and after |
|---|---|---|
| One hour of damaged messages into the decoder (a) | 12.7 billion, no crash. Memory 7 MB at the end | 3.5, 4.3 |
| One hour of damaged messages into live connections (a) | 86 million on 3.4 million connections, no crash. Memory 11 to 12.5 MB in the last ten minutes | the same run |
| Ten minutes of both at once | 2.3 billion and 10.7 million, no crash | 5.1, 3.2 |
| Ten minutes of random copies on three devices, release app | 8,812 clips, each arrived once on each device. Slowest 12 ms | 5.1, 3.2 |
| Ten minutes of a copy every 20 ms on private pasteboards, release app (a) | No crash. 2,440 clips got across, the last one after 89 ms | 4.0, 2.7 |

(a) Run before the source was split into smaller files, on the build with SHA-256 `3c38a94f724b…` (commit `396ed38`). The split was meant to change no behaviour, and an independent review found no change that matters.

A second agent also ran ten minutes of random actions on an earlier release build: copies, freezes, kills, pauses, removals and new ports. There were 186 actions and 275 comparisons, with no clip on a wrong device and none delivered twice. The app stayed at 11 MB.

The sync tests used the pretend clipboard or private pasteboards with their own names, separate profiles, and the loopback interface.

## What reviews found

Each milestone was reviewed by an agent that had not built it, and pairing and key checks had security reviews of their own. All serious findings were fixed and checked again. These mattered most:

| Found | Now |
|---|---|
| A copy made while the app was off was overwritten when it started (15 of 15 tries) | The app looks at the clipboard before it takes or gives a clip. 10 of 10 kept |
| Two devices could stay on different clips after a stall | One order for all clips. Checked in more than 13,000 simulated stories |
| A removed device could get itself trusted again | A device can no longer vouch for itself |
| One message could lock a device out for good | Limits on every counter that comes from a peer |
| A click meant for another button could accept a stranger's pairing link | The button waits a second, and the press must start on it. A link never interrupts another page |
| Pressing Return twice on a notice could remove a device | The keyboard focus never moves to such a button by itself |
| "Received by" could show before the clip was on the other clipboard | It waits for that device to confirm |
| After a silent network cut, reconnecting took up to 2.3 s | Under 0.9 s |
| The keyboard stopped working when the focused control vanished | Focus goes to the popup |
| First run could end without saying why nothing arrived | It names the reason and offers the way out |

Not every finding led to a change. The ones left as they are appear under known limits.

## Known limits

- **Old clips from a clipboard history.** If you fetch one just before the app stops, or while it is off, another device's clip can replace it at the next start.
- **After a long pause.** The first copy after 10 to 20 minutes without touching the Mac can take up to about a second.
- **A write that fails.** If another device can't put a clip on its clipboard, it gets it when it next reconnects or with your next copy.
- **Late privacy marks.** An app that marks a copy as private 60 ms or more after making it may be too late.
- **Discovery** needs IPv4. Somebody on the same network can hide a device from the nearby list, but can't pair with it.
- **Programs you run yourself** can control Clip Sync through its socket, as they can read your clipboard anyway.
- **Key exchange** is not post-quantum. `spake2`, used for the six-digit code, has never been audited.
- **Versions.** All devices should run the same one.
- **Clearing** the clipboard on one device does not clear it on the others.

## Checking the real clipboard

One Mac is enough. A stand-in device runs in Terminal with a private clipboard of its own. These steps were tried with two private clipboards, not with the real one.

1. Open `dist/Clip Sync.app`. It shows a QR code and a six-digit code.
2. In the project folder, start the stand-in:
   ```sh
   target/release/clipsync daemon --profile /tmp/clip-test --name "Test device" --bind 127.0.0.1 --port 0 --no-mdns --pasteboard clip-sync-test
   ```
3. In a second Terminal tab, pair it. Type the code when it asks:
   ```sh
   target/release/clipsync --profile /tmp/clip-test join 127.0.0.1
   ```
4. Copy some text anywhere. The popup should say "Received by Test device".
5. Send something the other way, then paste it anywhere:
   ```sh
   osascript -l JavaScript -e "ObjC.import('AppKit'); var p=\$.NSPasteboard.pasteboardWithName('clip-sync-test'); p.clearContents; p.setStringForType('Hello from the test device','public.utf8-plain-text')"
   ```
6. Copy a password from your password manager. The popup should not show it as sent.
7. Remove "Test device" in the popup, and stop the stand-in with Control-C.

## What was not tested

**Only the owner can check on this Mac**
- The real clipboard, and any permission question macOS asks about it
- Universal Clipboard and real password managers
- Real lock, sleep and switching users
- Opening at login. The popup should stay closed then
- VoiceOver itself. The tests read the same information it gets
- A click on the menu bar icon and its right-click menu, a second display, and a change between light and dark while open
- `clipsync://` links from a browser, the Local Network question, and battery use over a day

**Needs a second device**
- Real Wi-Fi, and finding devices over a real network. mDNS only ran on the loopback interface
- Switching between the local network and Tailscale. The two paths were simulated
- Real sleep and wake of a peer
- Scanning the QR code with a phone

## Dependencies

Checked on 25 December 2026 against the RustSec advisory database as of 24 December: 692 packages in `Cargo.lock`, three entries.

| Package | Entry | Does it affect us? |
|---|---|---|
| `curve25519-dalek` 4.1.3 | RUSTSEC-2026-0620, wrong results with AVX-512 | No. It needs an Intel or AMD processor with AVX-512 and a nightly compiler. We build with stable Rust. Move to 5.1 when `spake2` allows it |
| `paste` 1.0.15 | No longer maintained | No known fault |
| `ttf-parser` 0.25.1 | No longer maintained | No known fault |

No dependency in the macOS build is under the GPL or AGPL. `cbindgen` and `option-ext` are under MPL-2.0, which allows any licence for Clip Sync itself.
