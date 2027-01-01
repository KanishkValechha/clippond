# Clippond for Android

A thin Kotlin app around the same Rust engine that the Mac app uses. The engine (`crates/clippond-core`) does everything about devices, sync and trust. Kotlin does what only Android can: the clipboard, the foreground service, the network and the screens. `docs/DESIGN.md` says why it works as it does.

## Commands

Run them in `android/`. They need JDK 21 or later, `ANDROID_HOME` and `rustup target add aarch64-linux-android`. Gradle names any missing SDK package.

| To | Run |
| --- | --- |
| Build and lint | `./gradlew assembleDebug lintDebug` |
| Test on the computer | `./gradlew testDebugUnitTest`, and `cargo test -p clippond-android` for the bindings |
| Compare the screens with `app/src/test/screenshots` | `./gradlew verifyRoborazziDebug`, or `recordRoborazziDebug` after a change you meant |
| Test on an emulator | `e2e/run.py`, or `e2e/run.py pause` or `e2e/run.py keyboard` for some of it. `e2e/run.py update` replaces the app by a newer version, and is not part of the whole run. Run `e2e/run.py --release` before anybody installs the app, as R8 can break what works in a debug build |
| Measure the keyboard | `e2e/measure.py <emulator>`, with the release build and the probe installed there |
| Build the APK to install | `./gradlew assembleRelease` |

`e2e/run.py` needs an emulator named `clippond`:
`avdmanager create avd -n clippond -d pixel_7 -k "system-images;android-36;google_apis;arm64-v8a"`

A release build is signed if `~/.config/clippond/android-signing.properties` names a key (`storeFile`, `storePassword`, `keyAlias`). Losing that key means that nobody can update without installing again.

## Where things are

- `crates/clippond-android`: what Kotlin sees of the engine. UniFFI makes the Kotlin side while building. Never edit or commit that.
- `buildSrc`: the two Gradle tasks that build the Rust library and those bindings.
- `app/src/main/kotlin/app/clippond`, by feature:
  - `sync`: starts the engine, keeps it alive, and tells it about networks and the screen
  - `clipboard`: reads and writes Android's clipboard
  - `send`: the tile, the share sheet and the text menu
  - `pairing`, `home`, `settings`, `setup`: the screens
  - `update`: looks for new versions and has Android install them. `docs/DESIGN.md` says what is believed and when
  - `ui`: the theme, shared components, `Pages`, which moves from one page to the next, and `Words`, which has every sentence about a state
  - `keyboard`: the keyboard. `KeyboardService` connects its parts, and `docs/DESIGN.md` says why they are as they are:
    - `keys`: which keys there are, drawing them, and turning touches into keys
    - `typing`: turning keys into text in a field
    - `words`: suggestions, corrections and words drawn over the keys, without anything of Android
    - `bar`: the row above the keys, with words, tools, what was just copied and what the password manager offers
    - `panel`, `clips`, `emoji`, `stickers`: what takes the place of the keys
    - `settings`, `setup`, `look`: its settings, turning it on, and its colours
    - `themes`: choosing a theme and making one
- `words`, `emoji`: scripts that make the word lists and emoji data in `app/src/main/assets`, with their sources and licences. The app's build doesn't run them.
- `e2e`: drives the app on an emulator against a real daemon with a pretend clipboard.
- `probe`: a small app of its own that `e2e` installs on the emulator, to copy things there and to see what is on the clipboard. It is no part of Clippond.

## Rules

- Never rename `KeyboardService`. After an update Android would choose another keyboard.
- Raise `versionCode` with every release, or Android takes it for no update. Only the tests of updates use `-PtestVersion`.
- `SyncEngine` is the only place that starts the engine. The service, tile and screens all share it through `Context.app`.
- Screens take state and lambdas, so that they can be tested without the engine.
- Say "connected" only for `DeviceState.CONNECTED`. The Mac app words things the same way in `crates/clippond-desktop/src/words/`; keep the two alike.
- Never log clipboard contents, keys, pairing links or codes.
- Tests use made-up content and never touch a real clipboard.
- Never log what is typed, suggested or learned either. What is typed never leaves the phone, and only `CopyWatcher` hands anything from the keyboard to the engine.
- Android lets an app read the clipboard only while its window has the focus. That is why sending opens an activity that can't be seen. Only while our keyboard is in use may we read it at any time.
- The keyboard runs before the phone is first unlocked. Anything it does then must use only device-protected storage, and `unlocked()` tells when the rest is there.
- The keys are drawn on a canvas and typing waits for nothing. Measure again after a change there.
- In the keyboard's window, use no dialog, popup or dropdown of Compose. Android has no window for them there.
- The engine sleeps while the screen is off, and other devices then show the phone as asleep. That spares the battery, and nobody pastes on a dark phone.
- A clip over five minutes old never comes by itself, unless it was copied during the phone's last sleep. The engine sees to that, so always tell it about sleep and waking.
- Android shows toasts of an app in the background only if it may show notifications. Without that permission, the unseen activity stays until its toast is there.

## Where ideas came from

Ideas only. No code was copied, and `AGENTS.md` in the folder above says to keep it that way. That goes for other keyboards above all: no code, no layout files and no word lists of theirs.

- [clipsync-lab](https://github.com/harshp2008/clipsync-lab), Apache-2.0: sending from a tile through an activity that can't be seen, which reads once it has the focus.
- The iPhone's keyboard and Samsung Keyboard: hold the space bar, then slide to move the cursor.
- Code layout and conventions: Now in Android and Firezone (Apache-2.0), Ferrostar and uniffi-starter (BSD-3-Clause), Rayfish (MPL-2.0), Element X (AGPL), Mullvad VPN and KDE Connect (GPL).
