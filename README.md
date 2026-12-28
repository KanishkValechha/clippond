<p align="center">
  <img src="crates/clippond-desktop/assets/icon.svg" width="112" alt="">
</p>

<h1 align="center">Clippond</h1>

<p align="center">
  Copy on one device, paste on another.<br>
  Directly over your own network or Tailscale, with no server and no account.
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/connected-dark.png">
    <img src="docs/screenshots/connected-light.png" width="300" alt="The Clippond window: three devices, each with its state, and the last thing copied">
  </picture>
  &nbsp;&nbsp;
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/pairing-dark.png">
    <img src="docs/screenshots/pairing-light.png" width="300" alt="Pairing a device with a QR code or six digits">
  </picture>
</p>

Clippond works like Apple's Universal Clipboard, for devices that aren't all made by Apple. It is written in Rust and does one thing: keep your clipboard the same everywhere.

> [!NOTE]
> This is an early version. There are no downloads yet, so you build it yourself.

| | Status |
|---|---|
| macOS 13 or later | Works |
| Android 13 or later | Works. With Clippond's keyboard, copies go by themselves. Without it, sending takes a tap |
| Linux on Hyprland or Sway | Works in our tests. Not on GNOME or X11 |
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
git clone https://github.com/KanishkValechha/clippond.git
cd clippond
scripts/bundle-macos.sh
open "dist/Clippond.app"
```

Clippond then sits in the menu bar. To keep it, move it to your Applications folder.

### Linux

It needs a Wayland desktop that lets programs use the clipboard in the background. Hyprland and Sway do. GNOME and X11 aren't supported yet.

On Arch, and on Omarchy, build a package and install it. You need a current Rust.

```sh
git clone https://github.com/KanishkValechha/clippond.git
cd clippond
scripts/package-arch.sh
sudo pacman -U dist/clippond-*.pkg.tar.zst
```

Then open Clippond from your launcher. Its icon goes into the tray, and opening it again shows its window as well.

If a firewall is on, other devices can't reach this computer. Omarchy has ufw on from the start. Run `sudo ufw allow clippond`, or open TCP port 48653. Clippond shows that command when you pair a device and ufw is in the way. Without it, this computer can only pair and sync with devices that can be reached from here.

### Android

You need JDK 21 or later, the Android SDK, and Rust with the Android target. Set `ANDROID_HOME` to the SDK's folder. Then turn on USB debugging on the phone, connect it, and run:

```sh
rustup target add aarch64-linux-android
git clone https://github.com/KanishkValechha/clippond.git
cd clippond/android
./gradlew installDebug
```

Gradle names any missing part of the SDK.

What you copy on another device is on the phone's clipboard by itself. For the other way there are two ways:

- **Use Clippond's keyboard.** Android lets only the keyboard in use notice what is copied, so with it every copy goes by itself. It is a whole keyboard, with suggestions and swiping in six languages, emoji, your own stickers, and a history of what you copied. Turn it on in the app. What you type never leaves the phone.
- **Keep your keyboard and tap once.** Add the "Send clipboard" tile to Quick Settings, share to Clippond, or select text and choose "Send to computer".

## Pair your devices

1. Open Clippond on both devices.
2. With a phone, scan the QR code. With another computer, type the six-digit code.
3. Copy something.

Both devices need to be on the same network, or both on [Tailscale](https://tailscale.com). With Tailscale it also works away from home.

## How it works

Computers announce themselves on your network with mDNS, and devices talk over TLS 1.3. Each one has its own key, and accepts only the keys of devices you have paired. If two devices copy at about the same time, the later copy wins everywhere. If one device can't reach another, a third one passes the clip on.

[docs/DESIGN.md](docs/DESIGN.md) explains all of it, and why.

## Good to know

- All devices should run the same version.
- Clearing the clipboard on one device doesn't clear it on the others.
- Files aren't synced yet, only text and images, up to 50 MB.
- A clip that is more than five minutes old isn't sent by itself to a device that comes back. "Get last clip" fetches it.
- If an app marks a copy as private only after a moment, Clippond may already have sent it.
- On battery, a computer can show a device as connected for up to 17 seconds after it has vanished.
- Android: without Clippond's keyboard, a copy that you haven't sent can be replaced by the next one from another device.
- Android: the keyboard has suggestions and swiping in English, German, French, Spanish, Italian and Portuguese. Other languages have only their keys. A slip that makes another real word, such as "form" for "from", stays.
- Android: stickers and GIFs are your own pictures. There is no online search.
- Android: some phones show their maker's keyboard for passwords, and an update may switch back to it. On Android 13 the keyboard can vanish once on the first password screen after a restart. A tap on the field brings it back.
- Android: the keyboard has been used on a Samsung phone and tested on emulators. Phones of other makers haven't been tried.
- Linux: tested on Hyprland and Sway, in desktops made for the tests. It hasn't been used with a real Mac or phone yet. KDE Plasma has what it needs, but nobody has tried it.
- Linux: when you quit Clippond, a clip that came from another device leaves the clipboard. On Wayland the program that copied something has to be there for each paste.
- Linux: pictures are sent only from apps that offer them as PNG.
- Linux: the window is always in the upper right, as the bar doesn't tell where its icon is.
- On a computer, any program you run can control Clippond, as it can read your clipboard anyway.
- The six-digit pairing uses the `spake2` library, which has never had an independent audit. Neither has Clippond.

## Command line

`clippond` runs without a window, for scripts and computers without a screen:

```sh
cargo build --release -p clippond -p clippond-clipboard
target/release/clippond daemon    # start it
target/release/clippond pair      # in another terminal: show a link and a code
target/release/clippond --help    # everything else
```

## Contributing

Bug reports and pull requests are welcome. Please open an issue before a large change. [AGENTS.md](AGENTS.md) has the folder map, the commands for building and testing, and the rules for the code. They are for people too.

## License

The code is under the [MIT licence](LICENSE). The licences of the libraries come with each app and open from its settings. The keyboard's word lists and emoji data come from other projects and keep their own licences. They are listed in [android/words/README.md](android/words/README.md#sources) and at the top of [android/emoji/build.py](android/emoji/build.py).
