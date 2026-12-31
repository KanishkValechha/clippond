#!/bin/sh
# Has the app of this version replaced by a newer one while it runs, and sees whether
# that one takes over. Both are built for the test, the newer one from the same code.
#
# They need a build of their own because an app with a pretend clipboard doesn't look
# for updates otherwise. On Linux a package manager brings the new version. On macOS
# the app fetches it from a server on this computer, with throwaway keys. A program
# that was built for this refuses the real clipboard.
#
# The Mac app puts an icon in the menu bar for a minute or two. No window can be seen.
set -eu
cd "$(dirname "$0")/.."

export CARGO_TARGET_DIR="$PWD/target/update"
mkdir -p "$CARGO_TARGET_DIR"
built="$CARGO_TARGET_DIR/debug"
this="$CARGO_TARGET_DIR/this"
next="$CARGO_TARGET_DIR/next"

# Leaves this version in $this and the program of the next one in $built.
build_both() {
    rm -rf "$next"
    mkdir -p "$next" "$this"
    git ls-files -z --cached --others --exclude-standard | tar --null -T - -c | tar -x -C "$next"
    sed 's/^version = ".*"/version = "99.0.0"/' Cargo.toml >"$next/Cargo.toml"
    cargo build -p clippond-desktop -p clippond -p clippond-clipboard --bins
    cp "$built/clippond-desktop" "$built/clippond" "$this/"
    (cd "$next" && cargo build -p clippond-desktop --bin clippond-desktop)
}

run() {
    export CLIPPOND_BIN="$this/clippond"
    unset CARGO_TARGET_DIR
    sh scripts/e2e.sh update
}

on_linux() {
    # Nothing answers there.
    export CLIPPOND_TEST_UPDATES="http://127.0.0.1:9/ AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
    build_both
    export CLIPPOND_NEXT="$built/clippond-desktop" CLIPPOND_DAEMON="$this/clippond-desktop"
    run
}

on_macos() {
    work=$(mktemp -d "${TMPDIR:-/tmp}/clippond-test-update.XXXXXX")
    server=
    stop() {
        [ -z "$server" ] || kill "$server"
        # macOS remembers every app that has run. This one is about to go.
        "$launch_services/Support/lsregister" -u "$work/this/Clippond.app" || :
        defaults delete "$id" 2>/dev/null || :
        rm -f "$HOME/Library/Preferences/$id.plist"
        rm -rf "$work"
    }
    id=app.clippond.update-test
    launch_services=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework
    trap stop EXIT
    trap 'exit 130' INT TERM
    home=http://127.0.0.1:48660/
    # It is part of the program, so a new one each time would mean to build all again.
    key="$CARGO_TARGET_DIR/updates.key"
    sign_tool() {
        cargo run --quiet -p clippond-update --features signing --bin clippond-sign -- "$@"
    }
    [ -e "$key" ] || sign_tool new-key "$key" >/dev/null
    CLIPPOND_TEST_UPDATES="$home $(sign_tool public "$key")"
    export CLIPPOND_TEST_UPDATES
    build_both
    helper="$built/clippond-clipboard-helper"
    cp "$helper" "$this/"
    mkdir "$work/next" "$work/broken" "$work/ours" "$work/theirs"
    cp "$built/clippond-desktop" "$helper" "$work/next/"
    # It knows its version, and that is all.
    cp "$helper" "$work/broken/"
    echo '#include <stdio.h>
        int main(int n, char **a) { return n == 2 ? puts("99.0.0") < 0 : 1; }' |
        cc -x c -o "$work/broken/clippond-desktop" -
    for owner in ours theirs; do
        openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=Clippond update test" \
            -addext "keyUsage=critical,digitalSignature" \
            -addext "extendedKeyUsage=critical,codeSigning" \
            -keyout "$work/key.pem" -out "$work/certificate.pem" 2>/dev/null
        cat "$work/key.pem" "$work/certificate.pem" >"$work/$owner/macos-signing.pem"
    done

    # Packs a folder of programs with somebody's certificate.
    pack() {
        CLIPPOND_PROGRAMS="$1" CLIPPOND_KEYS="$work/$2" CLIPPOND_DIST="$3" \
            CLIPPOND_BUNDLE_ID="$id" sh scripts/bundle-macos.sh
    }
    # The same as a release, below a folder that a server can offer.
    offer() {
        folder="$work/offers/$1/download/v99.0.0"
        pack "$2" "$3" "$folder"
        mkdir -p "$work/offers/$1/latest/download"
        # Every release has something for the others too. Nobody fetches that here.
        sign_tool release "$key" "$home" 99.0.0 "A test." \
            "macos-aarch64=$folder/Clippond-99.0.0-macos-arm64.zip=13" \
            "android-aarch64=Cargo.toml" "linux-x86_64=Cargo.toml" \
            >"$work/offers/$1/latest/download/update.json"
    }
    pack "$this" ours "$work/this"
    offer good "$work/next" ours
    offer broken "$work/broken" ours
    offer theirs "$work/next" theirs
    # The tests choose what is offered now.
    port=${home##*:}
    python3 -m http.server --bind 127.0.0.1 --directory "$work/offers/now" "${port%/}" \
        2>"$work/offers/requests" >/dev/null &
    server=$!

    export CLIPPOND_NEXT="$work/offers" CLIPPOND_DAEMON_ARGS=--at-login
    export CLIPPOND_DAEMON="$work/this/Clippond.app/Contents/MacOS/Clippond"
    run
}

if [ "$(uname)" = Darwin ]; then on_macos; else on_linux; fi
