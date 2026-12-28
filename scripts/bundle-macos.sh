#!/bin/sh
# Builds dist/Clippond.app for this Mac: a release build, signed ad hoc, which
# is enough to run it here and not enough to give it to anyone.
set -eu
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
# The name of whoever builds it would be in the program, dozens of times. The flags
# keep it out of what Rust writes. Apple's shader compiler notes the build folder
# and takes no such flag, so that folder is outside of anybody's home. It is kept
# until the next restart, and ordinary builds are left alone.
export CARGO_TARGET_DIR="/tmp/clippond-build-$(id -u)"
mkdir -p -m 700 "$CARGO_TARGET_DIR"
if [ ! -O "$CARGO_TARGET_DIR" ] || [ -L "$CARGO_TARGET_DIR" ]; then
    echo "$CARGO_TARGET_DIR is not yours." >&2
    exit 1
fi
separator=$(printf '\037')
flags="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
flags="$flags$separator--remap-path-prefix=$PWD=/clippond"
packages="-p clippond-desktop -p clippond-clipboard"
CARGO_ENCODED_RUSTFLAGS="$flags" \
    cargo build --release $packages --bins

work=$(mktemp -d "${TMPDIR:-/tmp}/clippond-bundle.XXXXXX")
trap 'rm -rf "$work"' EXIT
app="$work/Clippond.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$work/icon.iconset"

cp "$CARGO_TARGET_DIR/release/clippond-desktop" "$app/Contents/MacOS/Clippond"
# The app looks for it beside itself.
cp "$CARGO_TARGET_DIR/release/clippond-clipboard-helper" "$app/Contents/MacOS/"

for size in 16 32 128 256 512; do
    for scale in 1 2; do
        name=icon_${size}x$size
        [ $scale = 1 ] || name=$name@2x
        sips -s format png -z $((size * scale)) $((size * scale)) \
            crates/clippond-desktop/assets/icon.svg --out "$work/icon.iconset/$name.png" >/dev/null
    done
done
iconutil -c icns "$work/icon.iconset" -o "$app/Contents/Resources/icon.icns"
sh scripts/licences.sh $packages >"$app/Contents/Resources/LICENCES.txt"

cat >"$app/Contents/Info.plist" <<END
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key><string>en</string>
    <key>CFBundleExecutable</key><string>Clippond</string>
    <key>CFBundleIconFile</key><string>icon</string>
    <key>CFBundleIdentifier</key><string>app.clippond</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleName</key><string>Clippond</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>CFBundleURLTypes</key>
    <array><dict>
        <key>CFBundleURLName</key><string>Clippond pairing link</string>
        <key>CFBundleURLSchemes</key><array><string>clippond</string></array>
    </dict></array>
    <key>LSEnvironment</key><dict><key>MallocLargeCache</key><string>0</string></dict>
    <key>LSMinimumSystemVersion</key><string>13.0</string>
    <key>LSUIElement</key><true/>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSBonjourServices</key><array><string>_clippond._tcp</string></array>
    <key>NSLocalNetworkUsageDescription</key><string>Clippond finds and talks to your other devices on this network.</string>
</dict>
</plist>
END
plutil -lint -s "$app/Contents/Info.plist"

# What is inside first, then the whole.
# The hardened runtime makes macOS ignore DYLD_ variables, so that nobody can slip
# in a library of theirs. The app needs no exception from it.
codesign --force --sign - --options runtime --identifier app.clippond.clipboard-helper \
    "$app/Contents/MacOS/clippond-clipboard-helper"
codesign --force --sign - --options runtime "$app"
codesign --verify --strict --deep "$app"

for program in "$app/Contents/MacOS/"*; do
    if strings -a "$program" | grep -q "$HOME"; then
        echo "The path of your home folder is in $program" >&2
        exit 1
    fi
done

mkdir -p dist
rm -rf "dist/Clippond.app"
mv "$app" dist/
du -sh "dist/Clippond.app"
