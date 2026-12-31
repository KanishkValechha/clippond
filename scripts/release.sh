#!/bin/sh
# Signs a release and publishes it. For the computer that has the keys.
#
#   scripts/release.sh keys              makes them, once, and shows their public halves
#   scripts/release.sh sign "<notes>"    signs what is in dist/. The app shows the notes
#   scripts/release.sh check             whether every device can update to it. Looks at the
#                                        last release on GitHub for that
#   scripts/release.sh publish           checks it, uploads it and checks it again
#
# Before that, build with bundle-macos.sh, "gradlew assembleRelease" and, on Linux,
# package-arch.sh. What comes from another computer has to be copied into dist/.
#
# It takes all three systems or none. If the package were missing, "pacman -Syu"
# would fail for everybody who uses our repository, and with it the update of their
# whole system.
#
# The keys are in ~/.config/clippond. Nothing here prints one, and docs/DESIGN.md
# says what happens if one is lost.
set -eu
umask 077
cd "$(dirname "$0")/.."

keys=${CLIPPOND_KEYS:-$HOME/.config/clippond}
repository=KanishkValechha/clippond
# Tests have places of their own.
dist=${CLIPPOND_DIST:-$PWD/dist}
releases=${CLIPPOND_RELEASES:-https://github.com/$repository/releases/}

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
mac=Clippond-$version-macos-arm64.zip
phone=clippond-$version-android-arm64.apk
package=clippond-$version-1-x86_64.pkg.tar.zst
built="$mac $phone $package clippond.db clippond.files"
made="$package.sig clippond.asc update.json"

work=$(mktemp -d "${TMPDIR:-/tmp}/clippond-release.XXXXXX")
export GNUPGHOME="$work/gnupg"
mkdir "$GNUPGHOME"
trap 'gpgconf --kill all 2>/dev/null || :; rm -rf "$work"' EXIT
trap 'exit 130' INT TERM

fail() {
    echo "$*" >&2
    exit 1
}
sign_tool() {
    cargo run --quiet --release -p clippond-update --features signing --bin clippond-sign -- "$@"
}
sha256() {
    openssl dgst -sha256 -r "$1" | cut -d' ' -f1
}
fingerprint() {
    gpg --batch --with-colons --show-keys "$1" | sed -n 's/^fpr:*\([0-9A-F]*\):/\1/p' | head -1
}
# The public keys that the apps believe.
keys_in_apps() {
    awk '/^const KEYS/ { on = 1 } on; on && /;$/ { exit }' crates/clippond-update/src/source.rs |
        grep -o '"[^"]*"' | tr -d '"' || :
}
all_there() {
    for file in "$@"; do
        [ -s "$dist/$file" ] || fail "$dist/$file is missing. Nothing can be published without it."
    done
}

# All of them at once, so that none can be forgotten.
create_keys() {
    new="$work/new"
    mkdir "$new"
    for name in updates updates-spare; do
        sign_tool new-key "$new/$name.key" >/dev/null
    done
    gpg --batch --quiet --passphrase '' --quick-generate-key "Clippond packages" ed25519 sign never
    gpg --batch --armor --export-secret-keys >"$new/packages.key"
    cat >"$work/certificate.conf" <<'END'
[req]
distinguished_name = name
x509_extensions = use
prompt = no
[name]
CN = Clippond
[use]
basicConstraints = critical, CA:false
keyUsage = critical, digitalSignature
extendedKeyUsage = critical, codeSigning
END
    openssl req -x509 -newkey rsa:2048 -nodes -sha256 -days 7300 -config "$work/certificate.conf" \
        -keyout "$work/key.pem" -out "$work/certificate.pem" 2>/dev/null
    cat "$work/key.pem" "$work/certificate.pem" >"$new/macos-signing.pem"
    mv "$new/"* "$keys/"
}

make_keys() {
    command -v gpg >/dev/null || fail "gpg is missing. It signs the package for Arch."
    mkdir -p "$keys"
    there=
    for name in updates.key packages.key macos-signing.pem updates-spare.key; do
        [ ! -e "$keys/$name" ] || there="$there $name"
    done
    case $there in
    "")
        # On another computer, for example. Tests have keys that no app knows.
        [ -n "${CLIPPOND_RELEASES:-}" ] || [ -z "$(keys_in_apps)" ] ||
            fail "There are keys already, but none in $keys. Bring them back from your copy."
        create_keys
        ;;
    # The spare one isn't here any more once it is where it belongs.
    " updates.key packages.key macos-signing.pem"*) ;;
    # A new one in its place would shut out everybody who has the app already.
    *) fail "Of the keys only these are in $keys:$there. Bring back the others from your copy." ;;
    esac
    for name in updates updates-spare; do
        [ -e "$keys/$name.key" ] || continue
        echo "$name.key, for KEYS in crates/clippond-update/src/source.rs:"
        echo "    $(sign_tool public "$keys/$name.key")"
    done
    echo "packages.key, for the README:"
    echo "    $(fingerprint "$keys/packages.key")"
    echo "macos-signing.pem, which bundle-macos.sh uses from now on."
    echo "Keep a copy of all of them somewhere else."
    [ ! -e "$keys/updates-spare.key" ] || echo "Then move updates-spare.key away from here."
}

sign() {
    # shellcheck disable=SC2086
    all_there $built
    gpg --batch --quiet --import "$keys/packages.key"
    rm -f "$dist/$package.sig"
    gpg --batch --quiet --detach-sign --no-armor "$dist/$package"
    gpg --batch --armor --export >"$dist/clippond.asc"
    sign_tool release "$keys/updates.key" "$releases" "$version" "$1" \
        "macos-aarch64=$dist/$mac=13" "android-aarch64=$dist/$phone=33" \
        "linux-x86_64=$dist/$package" >"$work/update.json"
    mv "$work/update.json" "$dist/"
    # For everybody to download.
    (cd "$dist" && chmod 644 $made)
    check
}

# A program that was built before the key was in it, or for a test, would never find
# another update.
knows_keys() {
    for each in $(keys_in_apps); do
        grep -qaF "$each" "$2" || fail "$1 doesn't know our keys. Build it again."
    done
}

# What macOS knows an app by.
requirement() { codesign -d -r- "$1" 2>&1 | sed -n 's/^#* *designated => //p'; }

check_mac_app() {
    ditto -x -k "$dist/$mac" "$work/mac"
    app="$work/mac/Clippond.app"
    codesign --verify --strict --deep "$app"
    ours=$(openssl x509 -in "$keys/macos-signing.pem" -outform der | openssl dgst -sha1 -r | cut -d' ' -f1)
    requirement "$app" | grep -qixF "identifier \"app.clippond\" and certificate leaf = H\"$ours\"" ||
        fail "The Mac app isn't signed with our certificate."
    knows_keys "$mac" "$app/Contents/MacOS/Clippond"

    ditto -x -k "$before/"*-macos-arm64.zip "$work/mac-before"
    theirs=$(requirement "$work/mac-before/Clippond.app")
    # The first releases had no certificate, and no updates either.
    case $theirs in
    *certificate*) [ "$(requirement "$app")" = "$theirs" ] || fail "$mac isn't signed like the one that people have." ;;
    esac
}

check_package() {
    # The tar of macOS leaves this to another program.
    command -v zstd >/dev/null || fail "zstd is missing. Without it nobody can look into $package."
    tar -xOf "$dist/$package" usr/bin/clippond-desktop >"$work/program"
    knows_keys "$package" "$work/program"
    ours=$(fingerprint "$dist/clippond.asc")
    grep -qF "$ours" README.md || fail "README.md doesn't name the key of the package, $ours."
    [ ! -e "$before/clippond.asc" ] || [ "$(fingerprint "$before/clippond.asc")" = "$ours" ] ||
        fail "$package isn't signed like the one that people have."
}

apk_tool() {
    tool=$(ls "${ANDROID_HOME:?It says where the tools for Android are.}"/build-tools/*/"$1" | sort -V | tail -1)
    shift
    "$tool" "$@"
}
# The words before it name the kind of signature, and differ between versions of apksigner.
signer() {
    apk_tool apksigner verify --print-certs "$1" |
        sed -n 's/^\(V[0-9.]* \)\{0,1\}Signer.* certificate SHA-256 digest: //p' | sort -u
}
version_code() { apk_tool aapt2 dump badging "$1" | sed -n "s/^package: .* versionCode='\([0-9]*\)'.*/\1/p"; }

# Android puts an app only over one with the same signature and a lower number.
check_phone_app() {
    apk_tool aapt2 dump badging "$dist/$phone" | grep -qF "versionName='$version'" ||
        fail "$phone is of another version."
    last=$(ls "$before/"*.apk)
    theirs=$(signer "$last")
    [ -n "$theirs" ] && [ "$(signer "$dist/$phone")" = "$theirs" ] ||
        fail "$phone isn't signed like the one that people have."
    [ "$(version_code "$dist/$phone")" -gt "$(version_code "$last")" ] ||
        fail "$phone needs a higher versionCode than the last release."
    unzip -p "$dist/$phone" 'lib/*/libclippond*.so' >"$work/program"
    knows_keys "$phone" "$work/program"
}

check() {
    # shellcheck disable=SC2086
    all_there $built $made
    key=$(sign_tool public "$keys/updates.key")
    if [ -z "${CLIPPOND_RELEASES:-}" ]; then
        keys_in_apps | grep -qxF "$key" ||
            fail "The apps don't know this key. Its public half belongs into KEYS in source.rs."
        [ "$(keys_in_apps | wc -l)" -ge 2 ] || fail "The apps know no spare key. It belongs into KEYS in source.rs."
    fi
    sign_tool check "$dist/update.json" "$releases" "$key" "$version" "$dist"
    grep -qF "versionName = \"$version\"" android/app/build.gradle.kts ||
        fail "android/app/build.gradle.kts has another version than Cargo.toml."

    # As a computer would that has only our public key.
    rm -rf "$GNUPGHOME" && mkdir "$GNUPGHOME"
    gpg --batch --quiet --import "$dist/clippond.asc"
    gpg --batch --quiet --verify "$dist/$package.sig" "$dist/$package" 2>/dev/null ||
        fail "The signature of $package is not good."
    tar -xOf "$dist/clippond.db" "clippond-$version-1/desc" >"$work/listed" 2>/dev/null ||
        fail "clippond.db is of another version."
    grep -qxF "$(sha256 "$dist/$package")" "$work/listed" ||
        fail "clippond.db is of another build of $package."

    # Tests have no real apps.
    if [ -z "${CLIPPOND_RELEASES:-}" ]; then
        [ "$(uname)" = Darwin ] || fail "Only a Mac can check the Mac app. Do this there."
        # A device takes only what fits to the version it has.
        before="$work/before"
        rm -rf "$before" "$work/mac" "$work/mac-before"
        gh release download --repo $repository --dir "$before" \
            --pattern '*.apk' --pattern '*-macos-arm64.zip' --pattern clippond.asc
        check_mac_app
        check_package
        check_phone_app
    fi
    echo "All files of $version are there and good."
}

publish() {
    check
    tag=v$version
    # shellcheck disable=SC2086
    if gh release view "$tag" --repo $repository >/dev/null 2>&1; then
        fail "There is a release $tag already."
    fi
    # Nobody sees a draft, so nobody can meet a release that is half there. The tag is
    # for the commit that was built, whatever else has come to main since.
    commit=$(git rev-parse HEAD)
    (cd "$dist" && gh release create "$tag" --repo $repository --draft --title "Clippond $version" \
        --target "$commit" --generate-notes $built $made)
    gh release download "$tag" --repo $repository --dir "$work/draft"
    for file in $built $made; do
        cmp "$dist/$file" "$work/draft/$file" || fail "The draft is not complete. It stays a draft."
    done
    gh release edit "$tag" --repo $repository --tag "$tag" --draft=false --latest
    for file in $built $made; do
        for from in "latest/download" "download/$tag"; do
            curl -fsSL --retry 5 --retry-all-errors -o "$work/public" "$releases$from/$file" &&
                cmp "$dist/$file" "$work/public" ||
                fail "It is public, but $from/$file is wrong. Until that is repaired, make the" \
                    "release before it the latest: gh release edit <its tag> --latest"
        done
    done
    echo "Clippond $version is out."
}

case "${1:-} $#" in
"keys 1") make_keys ;;
"sign 2") sign "$2" ;;
"check 1") check ;;
"publish 1") publish ;;
*)
    sed -n '2,/^set -eu/s/^# \{0,1\}//p' "$0" >&2
    exit 2
    ;;
esac
