#!/bin/sh
# Builds dist/Clippond.app and the zip for a release.
#
# It is signed with our own certificate where that is, in ~/.config/clippond. macOS
# then takes the next version for the same app, and the app can update itself. Without
# the certificate it is signed ad hoc, which is enough to run it on this Mac.
#
# test-update.sh has it pack CLIPPOND_PROGRAMS, a folder of programs that are built
# already, as an app that macOS doesn't take for the user's own.
set -eu
cd "$(dirname "$0")/.."

dist=${CLIPPOND_DIST:-$PWD/dist}
id=${CLIPPOND_BUNDLE_ID:-app.clippond}
packages="-p clippond-desktop -p clippond-clipboard"

build() {
    if [ -n "${CLIPPOND_TEST_UPDATES:-}" ]; then
        echo "CLIPPOND_TEST_UPDATES is set, and an app that is built with it is nobody's." >&2
        exit 1
    fi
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
    CARGO_ENCODED_RUSTFLAGS="$flags" \
        cargo build --release $packages --bins
    programs="$CARGO_TARGET_DIR/release"
    for program in clippond-desktop clippond-clipboard-helper; do
        if strings -a "$programs/$program" | grep -q "$HOME"; then
            echo "The path of your home folder is in $program" >&2
            exit 1
        fi
    done
}

programs=${CLIPPOND_PROGRAMS:-}
if [ -z "$programs" ]; then build; fi
version=$("$programs/clippond-desktop" --version)

work=$(mktemp -d "${TMPDIR:-/tmp}/clippond-bundle.XXXXXX")
keychain="$work/signing.keychain-db"
trap 'security delete-keychain "$keychain" 2>/dev/null || :; rm -rf "$work"' EXIT
trap 'exit 130' INT TERM
app="$work/Clippond.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$work/icon.iconset"

cp "$programs/clippond-desktop" "$app/Contents/MacOS/Clippond"
# The app looks for it beside itself.
cp "$programs/clippond-clipboard-helper" "$app/Contents/MacOS/"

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
    <key>CFBundleIdentifier</key><string>$id</string>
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
# The user's pairing links are for the user's app.
[ "$id" = app.clippond ] || plutil -remove CFBundleURLTypes "$app/Contents/Info.plist"
plutil -lint -s "$app/Contents/Info.plist"

# What is inside first, then the whole.
# The hardened runtime makes macOS ignore DYLD_ variables, so that nobody can slip
# in a library of theirs. The app needs no exception from it.
certificate="${CLIPPOND_KEYS:-$HOME/.config/clippond}/macos-signing.pem"
identity=-
if [ -e "$certificate" ]; then
    # A keychain for these few seconds. The user's own is left alone.
    CLIPPOND_PASSWORD=$(openssl rand -hex 16)
    export CLIPPOND_PASSWORD
    # macOS can't read what newer versions of OpenSSL write, so this is its own.
    /usr/bin/openssl pkcs12 -export -in "$certificate" -out "$work/signing.p12" -passout env:CLIPPOND_PASSWORD
    security create-keychain -p "$CLIPPOND_PASSWORD" "$keychain"
    security import "$work/signing.p12" -k "$keychain" -P "$CLIPPOND_PASSWORD" -T /usr/bin/codesign >/dev/null
    security set-key-partition-list -S apple-tool:,apple: -s -k "$CLIPPOND_PASSWORD" "$keychain" >/dev/null
    identity=$(openssl x509 -in "$certificate" -noout -fingerprint -sha1 | sed 's/.*=//; s/://g')
fi
sign() {
    if [ "$identity" = - ]; then
        codesign --force --sign - --options runtime "$@"
    else
        codesign --force --sign "$identity" --keychain "$keychain" --options runtime "$@"
    fi
}
sign --identifier $id.clipboard-helper "$app/Contents/MacOS/clippond-clipboard-helper"
sign "$app"
codesign --verify --strict --deep "$app"

mkdir -p "$dist"
rm -rf "$dist/Clippond.app"
mv "$app" "$dist/"
# Without what only this Mac has noted about the files. It would be in there as files
# of its own, which don't belong to a signed app.
ditto -c -k --keepParent --norsrc --noextattr --noqtn --noacl \
    "$dist/Clippond.app" "$dist/Clippond-$version-macos-arm64.zip"
du -sh "$dist/Clippond.app"
[ "$identity" != - ] || echo "It is signed for this Mac only."
