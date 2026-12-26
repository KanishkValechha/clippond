<p align="center">
  <img src="crates/clipsync-desktop/assets/icon.svg" width="112" alt="">
</p>

<h1 align="center">Clip Sync</h1>

<p align="center">
  Copy on one device, paste on another.<br>
  Directly over your own network or Tailscale, with no server and no account.
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/connected-dark.png">
    <img src="docs/screenshots/connected-light.png" width="300" alt="The Clip Sync window: three devices, each with its state, and the last thing copied">
  </picture>
  &nbsp;&nbsp;
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/pairing-dark.png">
    <img src="docs/screenshots/pairing-light.png" width="300" alt="Pairing a device with a QR code or six digits">
  </picture>
</p>

Clip Sync works like Apple's Universal Clipboard, for devices that aren't all made by Apple. It is written in Rust and does one thing: keep your clipboard the same everywhere.

> [!NOTE]
> This is an early version. There are no downloads yet, so you build it yourself.

| | Status |
|---|---|
| macOS 13 or later | Works |
| Android 13 or later | Works, about to be merged |
| Linux | Being built |
| Windows | Planned |

## Features

- **Text and images.** Links, formatted text and pictures arrive ready to paste.
- **Fast.** In tests on one Mac, text arrived within about 0.12 seconds of being copied, and usually sooner.
- **Pair once.** Scan a QR code or type six digits. A new device is then introduced to all your others.
- **Private.** Everything is encrypted between your devices. Nothing goes through a server of ours, because there isn't one. No tracking.
- **Leaves passwords alone.** What an app marks as private, as password managers do, is not sent.
- **Tells the truth.** "Received by Phone" appears only after the phone has said so, and a device that has gone away doesn't stay "Connected".
- **Light.** The Mac app is about 12 MB and uses about 30 MB of memory.

## Install

### macOS

You need a current [Rust](https://rustup.rs) and Xcode. If the build says that the Metal toolchain is missing, run `xcodebuild -downloadComponent MetalToolchain`.

```sh
git clone https://github.com/KanishkValechha/clipsync.git
cd clipsync
scripts/bundle-macos.sh
open "dist/Clip Sync.app"
```

Clip Sync then sits in the menu bar. To keep it, move it to your Applications folder.

## Pair your devices

1. Open Clip Sync on both devices.
2. With a phone, scan the QR code. With another computer, type the six-digit code.
3. Copy something.

Both devices need to be on the same network, or both on [Tailscale](https://tailscale.com). With Tailscale it also works away from home.

## How it works

Devices find each other with mDNS and talk over TLS 1.3. Each one has its own key, and accepts only the keys of devices you have paired. If two devices copy at about the same time, the later copy wins everywhere. If one device can't reach another, a third one passes the clip on.

[docs/DESIGN.md](docs/DESIGN.md) explains all of it, and why.

## Good to know

- All devices should run the same version.
- Clearing the clipboard on one device doesn't clear it on the others.
- Files aren't synced yet, only text and images.
- The six-digit pairing uses the `spake2` library, which has never had an independent audit. Neither has Clip Sync.

The [test results](docs/test-results-macos.md) list every measurement, known limit and thing nobody has tested yet.

## Command line

`clipsync` runs without a window, for scripts and computers without a screen:

```sh
cargo build --release -p clipsync -p clipsync-clipboard
target/release/clipsync daemon    # start it
target/release/clipsync pair      # in another terminal: show a link and a code
target/release/clipsync --help    # everything else
```

## Contributing

Bug reports and pull requests are welcome. Please open an issue before a large change. [AGENTS.md](AGENTS.md) has the folder map, the commands for building and testing, and the rules for the code. They are for people too.

## License

[MIT](LICENSE)
