# Clippond

A universal clipboard: copy on one device, paste on another. Devices talk to each other directly over the local network or Tailscale, with no server and no account. The apps for macOS, Linux and Android are built. So the core, the clipboard trait and the shared part of the desktop app stay free of anything only one system has.

It is written in Rust, with GPUI for the interface on the desktop and Kotlin with Compose on Android. What matters most is that it feels instant, never loses a copy, and never says something that isn't true.

- [docs/DESIGN.md](docs/DESIGN.md): how it works and why. Read the part you are about to change, and update it with the code
- [README.md](README.md#good-to-know): the limits that users should know

## Where things are

```
crates/
  clippond-core/            the engine, with no UI and no platform code
    src/api.rs                commands in, one View out: all a UI needs
    src/engine/               ties the rest together, one file per job
    src/clip/                 which clip wins: pure logic, no I/O
    src/peer/                 one paired device: dialling, sending, receiving
    src/connection/, tls/, net/, wire/    a connection, its keys, transport, messages
    src/identity.rs, store/   this device's key, and what is kept in the profile folder
    src/clock.rs, latch.rs    the computer's time (clip/clock.rs is the one devices share), a one-time signal
    src/pairing/, members/    trusting a device, and the shared list of devices
    src/discovery/            finding devices with mDNS
    src/caller_limits/        limits on strangers
    src/control/              the local socket for the command line and tests
    src/testing/              in-memory network, traffic faults, test clock
    tests/engine/             whole engines against each other, and sim/, the random stories
  clippond-clipboard/       the Clipboard trait and its backends
    src/fake.rs               in memory, for tests
    src/macos/app/, helper/   the app's half, and the process that touches the pasteboard
    src/linux/, thread/       Wayland, spoken by one thread
    src/conformance/          tests that every backend must pass
  clippond-update/          whether there is a new version, and whether to believe it
    src/bin/sign.rs           makes the keys and signs a release
  clippond/                 command line and daemon without a window
    tests/e2e/                real processes against each other
  clippond-desktop/         the app: an icon in the bar, and its popup
    src/updates/              looks for new versions and has them put in place
    src/app/, engine_host/    messages on the main thread, and the engine beside it
    src/popup/                one file per page
    src/controls/, field/, words/    controls, text field, everything the app says
    src/mac/, linux/          what only one system has, under the same names
  clippond-android/         what Kotlin sees of the engine, through UniFFI
android/                    the Android app. Read android/AGENTS.md before you change it
scripts/                    bundle and package, licences of the libraries, end-to-end tests, a
                            private desktop for tests on Linux, and the full test run
```

## Build and test

```sh
cargo check -p clippond-core                                          # quick
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test -p clippond-core --all-features                            # engine and simulation
cargo test -p clippond-clipboard --all-features                       # private pasteboards
cargo test -p clippond-desktop                                        # headless interface
scripts/e2e.sh [scenario]                                             # real processes
scripts/bundle-macos.sh                                               # dist/Clippond.app
scripts/test-macos.sh [part]                                          # all of it, about ten minutes
scripts/test-linux.sh [part]                                          # the same on Linux
scripts/package-arch.sh                                               # a package for Arch and Omarchy
scripts/test-update.sh                                                # a newer version replaces a running one
scripts/test-release.sh                                               # a release with throwaway keys (Arch)
scripts/test-release-phone.sh                                         # whether release.sh knows a good APK (needs ANDROID_HOME)
scripts/release.sh                                                    # the real one. Only when asked to
scripts/licences.sh -p clippond-desktop                               # the licences that go into a package
scripts/private-desktop.sh <command>                                  # a Wayland desktop nobody can see
```

On Linux the tests that need a desktop run themselves again in a private one. They need `sway`, `bwrap` and `grim`. With `DESKTOP=hyprland` they use Hyprland.

Before a commit: `cargo fmt --all`, clippy without warnings, and the tests of what you changed. Before a release: all of `scripts/test-macos.sh` and `scripts/test-linux.sh`. A random test prints its `CLIPPOND_SEED`, and the same seed tells nearly the same story again.

## Rules that protect the person at this computer

- **Never touch the real clipboard** in a test: no reading, printing or overwriting, and no `pbcopy` or `pbpaste`. Use `--fake-clipboard`, or `--pasteboard` with a name of its own. `generalPasteboard` appears only in `crates/clippond-clipboard/src/bin/helper.rs`, and a test checks that. On Linux, tests use the clipboard of a private desktop, and never `wl-copy` or `wl-paste` outside of one.
- **Never start the app or `clippond daemon` without options** in a test. That uses the real clipboard, profile and network. Give each test a `--profile` in a temporary folder.
- **Stay on the loopback interface.** Don't connect to or advertise to other machines.
- **No visible windows or stolen focus**, unless you were asked to measure or show one. Then keep it short.
- **Nothing in the Keychain, no login items, no system packages** without asking.
- **One heavy job at a time**, builds included, with at most 4 jobs and 4 test threads: `CARGO_BUILD_JOBS=4 nice -n 10 cargo test ... -- --test-threads=4`. Wait while the load average is above 10. Too much at once has brought this Mac down before.
- **Never log a clip, its hash, a code, a link or a key**, not even in an error.
- **Never ask GitHub for updates in a test, and never touch the keys in `~/.config/clippond`.** Tests make their own.
- Leave no processes running.

## Code

- **One file, one job** that a newcomer can name. Aim for 200 to 500 lines. A module that outgrows its file becomes a folder: `mod.rs` explains it and holds its main types.
- **Tests sit beside what they test.** Short ones at the end of the file, longer ones in `tests.rs` or `tests/<topic>.rs`.
- **Names say what a thing is** without the comment beside them. Plain networking and Rust words, no puns.
- **Comments say why.** What the code does should be plain from the code.
- **Visibility as narrow as it can be.** No dead code, no options for later, no `#[allow]` to quiet a warning.
- **Decide in plain functions, act elsewhere.** `clip/` gets the time and the facts passed in, so every rule can be tested without a network.
- **Locks are short.** Never hold one across an `await`, a clipboard call or a hash, unless a comment there says why. The lock order is at `Core` in `engine/mod.rs`.
- **Everything from another device is hostile** until checked: limits on every size, count and counter.
- **The interface tells the truth.** "Received by" shows only after that device said so.
- **A bug gets a test that fails without its fix.** Don't loosen a test or a limit to make it pass.
- **What goes over the wire, into files, or through the socket and options** has names other versions rely on. Don't rename those.

Commits are small and build by themselves: `core: split pairing into the offer, the link and the exchange`. Areas are `core`, `update`, `clipboard`, `cli`, `desktop`, `android`, `scripts` and `docs`.

## Where the structure comes from

Ideas only. No code was copied. Keep it that way: learn from other projects and credit them here, but don't copy, port or closely rewrite their code, whatever the licence. If there seems to be no other way, ask first.

- [h2](https://github.com/hyperium/h2): one shared state with a file per job, as in `engine/` and `peer/`
- [quinn-proto](https://github.com/quinn-rs/quinn): sending, receiving and state apart, and tests by topic with their helpers beside them
- [zbus](https://github.com/z-galaxy/zbus): both sides of an exchange next to each other, as in `pairing/`, `control/` and `macos/`
- [GPUI](https://github.com/zed-industries/gpui) and [gpui-component](https://github.com/longbridge/gpui-kit), both Apache-2.0: state apart from drawing, and a folder per component
- KDE and [Omarchy](https://github.com/omacom/omarchy): how a password manager marks a copy on Linux, and how a clipboard history goes by it
- [Sparkle](https://github.com/sparkle-project/Sparkle), [Tauri](https://github.com/tauri-apps/plugins-workspace) and [TUF](https://theupdateframework.io): a signed list beside the files, and never back to an older version
- Zed, Tailscale and Chromium: leave a package to the package manager, notice that it was replaced, and start again
- [Signal for Android](https://github.com/signalapp/Signal-Android) (AGPL): an update through Android's own installer sessions
- [clipsync-lab](https://github.com/harshp2008/clipsync-lab), Apache-2.0: the idea behind the Android tile, which opens an activity that can't be seen and reads the clipboard once that has the focus

The Linux app follows published specifications: `ext-data-control` and `wlr-data-control` for the clipboard, and those for tray icons, desktop entries, autostart and the desktop portal.

`android/AGENTS.md` has more of them for the Android app.

The Zed editor is GPL and Cap's app is AGPL. Read them for ideas if you like, but never copy from them.
