# Test results on Android

Results for the release build `clippond-android-0.1.0.apk`, tested on 26 December 2026. All 16 tests of the whole app passed, as did all tests of its parts. That covers copying both ways, pictures, pairing, lost connections and a restarted phone. Sending from the phone takes a tap.

**Every result and number here is from an emulator.** An earlier build was tried by hand on a real Samsung phone, where sync worked from the Mac to the phone and from the phone to the Mac. This one hasn't been on a real phone. [samsung-checks.md](samsung-checks.md) has the checks for that, and [What was not tested](#what-was-not-tested) lists the rest.

| | |
|---|---|
| Phone | Android emulator, Pixel 7 with Android 16 (API 36), 3 cores, 1.5 GB |
| Computer | The headless `clippond` daemon with a pretend clipboard, on a MacBook Air (M5) |
| App | SHA-256 `7fb1f4357f7f…`, 8.2 MB, for 64-bit ARM phones with Android 13 or later |
| Network | The emulator's own, inside one computer. No Wi-Fi was involved |

## Measurements

From a copy on the computer until the phone confirms that it is on its clipboard. Every copy had different content. Pictures take as long as the emulator's network needs, about 10 MB a second.

| | Median | Worst |
|---|---|---|
| Text, 50 copies | 5 ms | 37 ms |
| 2 MB picture, 15 copies | 200 ms | 240 ms |
| 10 MB picture, 15 copies | 1.0 s | 1.4 s |
| From the power button to connected, 5 times | 0.29 s | 0.31 s |
| Opening the app from nothing, 5 times | 0.15 s | 0.17 s |

| | |
|---|---|
| Memory | 37 MB |
| Processor while connected and idle, screen on | 0.03 s in a minute |
| Processor with the screen off | too little to measure |

The Mac's load average was 2 to 6. A real phone has a slower processor and a real network, so expect other numbers there.

## What ran

| Part | Result |
|---|---|
| Android lint, with warnings as errors | ok |
| Kotlin tests on the computer, with pictures of the screens, some of them dark or with large text | 26 passed, 0 failed |
| Rust tests of the engine and the bindings, and Clippy with warnings as errors | 362 passed, 0 failed, 4 ignored |
| Rust tests of the clipboard crate | 78 passed, 0 failed, 2 ignored |
| Real processes against each other on the Mac (`scripts/e2e.sh`), as the engine changed | ok |
| The whole app on the emulator (`e2e/run.py --release`) | 16 passed, 0 failed |

The tests of the whole app work the screens as a person would. A second app copies things on the phone and looks at what is on its clipboard:

| Test | Time to recover or finish |
|---|---|
| Pair by link and by six-digit code | |
| Text and pictures from the computer | under 1.5 s with the test's own delay |
| Send text and a picture with the tile, and both from the share sheet. A copy marked as private stays on the phone | |
| Android kills the app | back after 1.1 s |
| The computer crashes | the phone stops saying "Connected" within half a second |
| The network goes away and comes back | connected again after 1.5 s |
| Screen off and on. A clip copied meanwhile arrives, also after more than five minutes | |
| Notifications not allowed | a message still says what was sent |
| Pause, and removal by the computer | |
| Restart the phone | connected again with nothing opened |

The tests ran in parts, as the emulator needs too much memory for this Mac after a restart inside a long run. The app was the same build throughout.

## Known limits

- **Sending takes a tap.** Android lets no ordinary app read the clipboard in the background.
- **Some copies are left out on purpose:** anything an app marks as sensitive, and files that aren't pictures.
- **The screen is off:** the phone shows as asleep and gets the clip when it wakes. If it doesn't connect within five seconds of waking, or the clip is from before it fell asleep, the clip waits for "Get last clip" if it is over five minutes old.
- **A copy that nobody sent can be replaced.** Android doesn't tell Clippond that something was copied on the phone. So the next clip from another device takes its place, even if it was copied a little earlier.
- **Paused devices.** A device that is paused still shows as "Connected · paused there" in its own row, as on the Mac.
- **Android's clipboard message.** Android may show that Clippond pasted from the clipboard.
- **Versions.** All devices should run the same one.

## What was not tested

**Needs a Samsung phone** ([steps](samsung-checks.md))
- Whether One UI or Samsung's battery saving stops the app, and a whole night of that
- Battery use over a day. The engine asks a silent device for a sign of life every few seconds while the screen is on, and nobody has measured what that costs a real radio
- Scanning the QR code with a real camera
- What the lock screen or the keyboard shows of a clip that has arrived

**Needs a real network**
- Finding devices by themselves. An emulator hears nothing from the local network, so every test gave the address in the link
- Real Wi-Fi, Tailscale, and switching between them

**Not tried at all**
- This build against the window of the Mac app. The tests use the daemon, which runs the same engine
- TalkBack itself. A reviewer read the labels in the code
- An app that really draws over ours. The protection is in place but was not attacked
- Android 13, 14 and 15, tablets and foldables

## Dependencies

No dependency of the app is under the GPL or AGPL. The UniFFI crates are under MPL-2.0, which allows any licence for Clippond itself. The app doesn't yet list the licences of its libraries. **Do that before giving the app to anybody else.**
