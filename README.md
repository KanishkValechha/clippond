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
> This is an early version. [Download it](https://github.com/KanishkValechha/clippond/releases/latest) for macOS, Android and Arch Linux.

| | Status |
|---|---|
| macOS 13 or later, on Apple silicon | Works. Not on Intel Macs |
| Android 13 or later, on 64-bit ARM | Works. With Clippond's keyboard, copies go by themselves. Without it, sending takes a tap |
| Linux on Hyprland or Sway | Works in our tests. Not on GNOME or X11 |
| Windows | Planned |

## Features

- **Text and images.** Links, formatted text and pictures arrive ready to paste.
- **Fast.** In tests on one Mac, text arrived within about 0.12 seconds of being copied, and usually sooner.
- **Pair once.** Scan a QR code or type six digits. A new device is then introduced to all your others.
- **Private.** What you copy is encrypted between your devices. Nothing goes through a server of ours, because there isn't one. No tracking. Once a day Clippond asks GitHub [whether there is a new version](#updates), unless you turn that off. It asks nobody else for anything.
- **Leaves passwords alone.** What an app marks as private, as password managers do, is not sent.
- **Tells the truth.** "Received by Phone" appears only after the phone has said so, and a device that has gone away doesn't stay "Connected".
- **Light.** The Mac app is about 12 MB and uses about 30 MB of memory.

## Install

Every file is on the [page of the latest release](https://github.com/KanishkValechha/clippond/releases/latest), under "Assets".

### macOS

You need a Mac with Apple silicon and macOS 13 or later.

1. Download the file that ends in `macos-arm64.zip` and open it. Safari may have unpacked it already.
2. Move Clippond to your Applications folder and open it. macOS blocks it, because Apple hasn't checked this app: it isn't notarized. Close the warning, and don't click "Move to Trash".
3. Open System Settings, then Privacy & Security. Scroll down to Security. Click "Open" if there is such a button, and then "Open Anyway". They are there for about an hour after you tried to open the app.
4. Confirm that you want to open it, and enter your login password if macOS asks for it.

Clippond then sits in the menu bar, and its window opens below the icon. If you see no window, click the icon, and once more if nothing happens. If macOS asks whether it may find devices on your local network, allow it. If Clippond says that it can't read what you copy, click "Allow…" there and choose "Always Allow" for Clippond in System Settings.

Apple describes these steps in [Open a Mac app from an unknown developer](https://support.apple.com/guide/mac-help/open-a-mac-app-from-an-unknown-developer-mh40616/mac).

### Android

You need Android 13 or later and a 64-bit ARM phone, which nearly all of them are.

1. On the phone, download the file that ends in `android-arm64.apk` and open it.
2. The first time, Android says that your browser, or the app you opened the file with, may not install apps. Tap "Settings", turn on "Allow from this source" and go back. You can turn it off again afterwards.
3. Tap "Install", then open Clippond and [pair it](#pair-your-devices) with a computer.

On a Samsung phone, Auto Blocker may refuse the installation. Turn it off under Settings, Security and privacy, Auto Blocker, and open the file again. Turn it back on once Clippond is installed. If Android says that the developer isn't verified, [Google explains how to allow the app](https://support.google.com/android/answer/17588095). That takes a day.

What you copy on another device is on the phone's clipboard by itself. To send from the phone, you have two choices:

- **Use Clippond's keyboard.** In the background, Android lets only the keyboard in use notice what is copied. So with it your copies go by themselves. It is a whole keyboard, with suggestions and swiping in six languages and Hinglish, emoji, your own stickers, and a history of what you copied. To turn it on, open Clippond's settings and tap "Keyboard", "Set up" and "Open the list". Turn on Clippond in that list and come back. Then tap "Choose keyboard" and choose Clippond. Android warns you in its list that a keyboard may collect what you type, as it does for every keyboard. What you type with this one never leaves the phone.
- **Keep your keyboard and tap once.** Add the "Send clipboard" tile to Quick Settings, share to Clippond, or select text and choose "Send to computer".

### Linux

It needs a Wayland desktop that lets programs use the clipboard in the background. Hyprland and Sway do. GNOME and X11 aren't supported yet.

There is a package for Arch and Omarchy, on 64-bit Intel and AMD computers. It is built on a current Arch, so update your system first. Download the file that ends in `x86_64.pkg.tar.zst`, delete any older one from that folder, and install it:

```sh
sudo pacman -U ~/Downloads/clippond-*-x86_64.pkg.tar.zst
```

Then open Clippond from your launcher. Its icon goes into the tray, and opening it again shows its window as well.

A firewall can keep other devices from reaching this computer. Omarchy has ufw on from the start. Run this once:

```sh
sudo ufw allow clippond
```

With another firewall, open TCP port 48653. Clippond shows the ufw command when you pair a device and ufw is in the way. Without it, this computer can only pair and sync with devices that can be reached from here.

### Updates

Clippond keeps itself up to date. Once a day it fetches one small file from this project's releases on GitHub, and a new version comes from there too. In the settings you can turn off "Install by itself", or "Look for new versions" as well. "Check now" there looks right away.

GitHub sees the internet address of your device and that it runs Clippond, and with a download also which version for which system. No name and no ID is sent. Clippond uses a new version only if it carries our signature, and your devices never pass one on to each other.

- **macOS.** A new version is installed while nobody uses Clippond, and your devices stay paired. If you don't want to wait for that, click "Restart now".
- **Android.** Tap "Update" when the first new version comes, and allow Clippond to install apps, which Android asks for once. After that new versions are installed while the screen is off. On a Samsung phone, turn Auto Blocker off for it.
- **Arch and Omarchy.** Add our packages to your system once, and new versions come with your normal updates, such as `omarchy update`:

  ```sh
  curl -fLo /tmp/clippond.asc https://github.com/KanishkValechha/clippond/releases/latest/download/clippond.asc
  sudo pacman-key --add /tmp/clippond.asc
  sudo pacman-key --lsign-key E906011829C1C053374813A10632D06DA3004070
  printf '\n[clippond]\nSigLevel = Required DatabaseOptional\nServer = https://github.com/KanishkValechha/clippond/releases/latest/download\n' | sudo tee -a /etc/pacman.conf
  ```

  From then on pacman asks GitHub with every update of your system, whatever you chose in Clippond, and it tells every server its own version and your type of processor. Clippond restarts by itself when that disturbs nobody. If GitHub is down, pacman stops until it is back, or until you put a `#` before these three lines in `/etc/pacman.conf`. `omarchy refresh pacman` and a change of Omarchy's channel write that file anew. Run the last command again after them. Without all this, Clippond still tells you about new versions, and you install the next package by hand.

Versions up to 0.1.1 don't look for updates. Install the next one by hand, over the old one.

## Pair your devices

Both devices need to be on the same network, or both on [Tailscale](https://tailscale.com). With Tailscale it also works away from home.

1. Open Clippond on a computer. It shows a QR code and six digits. If it already has a device, click "Pair another device" first.
2. Open Clippond on the other device.
   - On a phone, tap "Scan the code on your computer", or "Pair another device" if it already has one. Allow the camera and scan the QR code.
   - On another computer, click "Pair another device" if it already has one. Choose the first computer under "Nearby computers", type its six digits and click "Pair".
   - If the first computer isn't listed, as over Tailscale, click "Copy link" there and send the link to the other one, for example in a message to yourself. Click "Enter a link or code" on the other one, paste the link and click "Pair". A link works for two minutes.
3. Copy something on the computer and paste it on the other device.

## How it works

Computers announce themselves on your network with mDNS, and devices talk over TLS 1.3. Each one has its own key, and accepts only the keys of devices you have paired. If two devices copy at about the same time, the later copy normally wins everywhere. If one device can't reach another, a third one passes the clip on.

[docs/DESIGN.md](docs/DESIGN.md) explains all of it, and why.

## Good to know

- All devices should run the newest version. Older ones, from 0.1.0 on, still work together with it.
- Clearing the clipboard on one device doesn't clear it on the others.
- Files aren't synced yet, only text and images, up to 50 MB.
- A clip that is more than five minutes old isn't sent by itself to a device that comes back. To fetch it there, open the details of the device that has the clip and choose "Get last clip". A phone that has just woken up usually gets what was copied while it slept.
- If an app marks a copy as private only after a moment, Clippond may already have sent it.
- On battery, a computer can show a device as connected for up to 17 seconds after it has vanished.
- Android: without Clippond's keyboard, a copy that you haven't sent can be replaced by the next one from another device.
- Android: the keyboard has suggestions and swiping in English, German, French, Spanish, Italian, Portuguese and Hinglish. Other languages have only their keys. A slip that makes another real word, such as "form" for "from", stays. Only with Hinglish does a rare word give way to a common one that fits far better.
- Android: stickers and GIFs are your own pictures. There is no online search.
- Android: some phones show their maker's keyboard for passwords, and an update may switch back to it. On Android 13 the keyboard can vanish once on the first password screen after a restart. A tap on the field brings it back.
- Android: the keyboard has been used on a Samsung phone and tested on emulators. Phones of other makers haven't been tried.
- Linux: tested on Hyprland and Sway, in desktops made for the tests, and used on one Omarchy computer with a real phone. It hasn't been used with a real Mac yet. KDE Plasma has what it needs, but nobody has tried it.
- Linux: when you quit Clippond, a clip that came from another device leaves the clipboard. On Wayland the program that copied something has to be there for each paste.
- Linux: pictures are sent only from apps that offer them as PNG.
- Linux: the window is always in the upper right, as the bar doesn't tell where its icon is.
- On a computer, any program you run can control Clippond, as it can read your clipboard anyway.
- The six-digit pairing uses the `spake2` library, which has never had an independent audit. Neither has Clippond.

## Build it yourself

You need a current [Rust](https://rustup.rs) and the code:

```sh
git clone https://github.com/KanishkValechha/clippond.git
cd clippond
```

**macOS.** You need Xcode. If the build says that the Metal toolchain is missing, run `xcodebuild -downloadComponent MetalToolchain`.

```sh
scripts/bundle-macos.sh
open "dist/Clippond.app"
```

**Arch and Omarchy.**

```sh
scripts/package-arch.sh
sudo pacman -U dist/clippond-*.pkg.tar.zst
```

**Android.** You need JDK 21 or later and the Android SDK. Set `ANDROID_HOME` to the SDK's folder. Then turn on USB debugging on the phone, connect it, and run:

```sh
rustup target add aarch64-linux-android
cd android
./gradlew installDebug
```

Gradle names any missing part of the SDK. This build is an app of its own, beside the one from the releases page.

## Command line

`clippond` runs without a window, for scripts and for the terminal. On Linux it still needs a desktop with a clipboard. The Linux package has it. Elsewhere, build it:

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
