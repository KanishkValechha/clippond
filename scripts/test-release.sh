#!/bin/sh
# Goes through a whole release with throwaway keys, a pretend GitHub on this computer
# and pretend files, and then updates to it with pacman, in a root of its own.
# For Arch Linux. Nothing is installed, and nothing leaves this computer.
set -eu
cd "$(dirname "$0")/.."

work=$(mktemp -d "${TMPDIR:-/tmp}/clippond-test-release.XXXXXX")
server=
stop() {
    [ -z "$server" ] || kill "$server"
    GNUPGHOME="$work/pacman-keys" gpgconf --kill all 2>/dev/null || :
    rm -rf "$work"
}
trap stop EXIT
trap 'exit 130' INT TERM

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
package=clippond-$version-1-x86_64.pkg.tar.zst
mkdir "$work/bin" "$work/dist" "$work/github" "$work/root"

# What release.sh uses of GitHub's own program.
cat >"$work/bin/gh" <<'END'
#!/bin/sh
set -eu
action=$2 tag=$3
shift 3
case $action in
view) [ -e "$GITHUB/download/$tag" ] ;;
create)
    mkdir "$GITHUB/draft"
    echo "$*" >"$GITHUB/created"
    for file in "$@"; do [ ! -f "$file" ] || cp "$file" "$GITHUB/draft/"; done
    ;;
download) while [ "$1" != --dir ]; do shift; done; cp -r "$GITHUB/draft" "$2" ;;
edit)
    mkdir -p "$GITHUB/download" "$GITHUB/latest"
    mv "$GITHUB/draft" "$GITHUB/download/$tag"
    ln -sfn "../download/$tag" "$GITHUB/latest/download"
    ;;
esac
END
chmod +x "$work/bin/gh"
python3 -u -m http.server --bind 127.0.0.1 --directory "$work/github" 0 >"$work/server" 2>/dev/null &
server=$!
until grep -q port "$work/server"; do sleep 0.1; done
port=$(sed 's/.* port \([0-9]*\) .*/\1/' "$work/server")

export GITHUB="$work/github" PATH="$work/bin:$PATH"
export CLIPPOND_KEYS="$work/keys" CLIPPOND_DIST="$work/dist"
export CLIPPOND_RELEASES="http://127.0.0.1:$port/"

passes() {
    what=$1
    shift
    "$@" >"$work/said" 2>&1 || { cat "$work/said"; echo "FAIL  $what"; exit 1; }
    echo "ok    $what"
}
refuses() {
    what=$1 why=$2
    shift 2
    if "$@" >"$work/said" 2>&1; then echo "FAIL  $what"; exit 1; fi
    grep -q "$why" "$work/said" || { cat "$work/said"; echo "FAIL  $what, but not for that"; exit 1; }
    echo "ok    $what"
}
# A package that holds nothing but its version.
make_package() {
    mkdir -p "$work/$1"
    cat >"$work/$1/PKGBUILD" <<END
pkgname=clippond
pkgver=$1
pkgrel=1
arch=(x86_64)
package() { install -d "\$pkgdir/usr/share" && echo $1 >"\$pkgdir/usr/share/clippond"; }
END
    (cd "$work/$1" && BUILDDIR="$work/$1" PKGDEST="$2" makepkg --nodeps --noconfirm)
}

make_package 0.0.1 "$work" >/dev/null 2>&1
make_package "$version" "$work/dist" >/dev/null 2>&1
repo-add --quiet "$work/clippond.db.tar.gz" "$work/dist/$package"
cp "$work/clippond.db" "$work/clippond.files" "$work/dist/"
echo mac >"$work/dist/Clippond-$version-macos-arm64.zip"

passes "makes the keys" scripts/release.sh keys
before=$(cat "$work/keys/"* | sha256sum)
mv "$work/keys/macos-signing.pem" "$work/lost"
refuses "makes none anew if one is lost" "Bring back the others" scripts/release.sh keys
mv "$work/lost" "$work/keys/macos-signing.pem"
mkdir "$work/spare"
cp "$work/keys/updates-spare.key" "$work/spare/"
refuses "nor if only the spare one is left" "Bring back the others" \
    env CLIPPOND_KEYS="$work/spare" scripts/release.sh keys
passes "looks at them again" scripts/release.sh keys
grep -qE '^    [0-9A-F]{40}$' "$work/said" || { echo "FAIL  no fingerprint for the README"; exit 1; }
[ "$before" = "$(cat "$work/keys/"* | sha256sum)" ] || { echo "FAIL  a key was replaced"; exit 1; }
[ -z "$(find "$work/keys" -type f -perm /077)" ] || { echo "FAIL  others can read a key"; exit 1; }
refuses "signs nothing if a file is missing" "android-arm64.apk is missing" scripts/release.sh sign "Notes."
echo phone >"$work/dist/clippond-$version-android-arm64.apk"
passes "signs" scripts/release.sh sign "Notes."
echo more >>"$work/dist/clippond-$version-android-arm64.apk"
refuses "publishes nothing that was changed since" "not the file that was signed" scripts/release.sh publish
echo phone >"$work/dist/clippond-$version-android-arm64.apk"
mv "$work/dist/clippond.db" "$work/away"
refuses "publishes nothing without the list for pacman" "clippond.db is missing" scripts/release.sh publish
mv "$work/away" "$work/dist/clippond.db"
passes "publishes" scripts/release.sh publish
passes "and the tag is for this commit" grep -qF -e "--target $(git rev-parse HEAD) " "$work/github/created"
refuses "publishes nothing twice" "already" scripts/release.sh publish

# From here on as on somebody's computer.
mkdir -p "$work/root/var/lib/pacman" "$work/root/var/cache/pacman/pkg"
mkdir -m 700 "$work/pacman-keys"
cat >"$work/pacman.conf" <<END
[options]
Architecture = x86_64
SigLevel = Required DatabaseOptional
LocalFileSigLevel = Optional
[clippond]
SigLevel = Required DatabaseOptional
Server = ${CLIPPOND_RELEASES}latest/download
END
pacman_here() {
    fakeroot pacman --root "$work/root" --cachedir "$work/root/var/cache/pacman/pkg" \
        --gpgdir "$work/pacman-keys" --config "$work/pacman.conf" --logfile "$work/pacman.log" \
        --hookdir "$work/root" --disable-sandbox --noconfirm "$@"
}
installed() { [ "$(cat "$work/root/usr/share/clippond")" = "$1" ]; }
keys_here() { fakeroot pacman-key --gpgdir "$work/pacman-keys" --config "$work/pacman.conf" "$@"; }

passes "the version before is installed by hand" pacman_here -U "$work/clippond-0.0.1-1-x86_64.pkg.tar.zst"
passes "pacman has keys of its own" keys_here --init
# Otherwise it would look for unknown keys on the internet.
echo disable-dirmngr >>"$work/pacman-keys/gpg.conf"
refuses "nothing is installed from an unknown key" "could not be looked up remotely\|unknown trust\|required key missing" \
    pacman_here -Syu
curl -fsSo "$work/clippond.asc" "${CLIPPOND_RELEASES}latest/download/clippond.asc"
passes "our key is added" keys_here --add "$work/clippond.asc"
fingerprint=$(gpg --homedir "$work/pacman-keys" --show-keys --with-colons "$work/clippond.asc" |
    sed -n 's/^fpr:*\([0-9A-F]*\):/\1/p' | head -1)
passes "and trusted" keys_here --lsign-key "$fingerprint"

# Somebody else's package under our name. Its list fits, so only the signature can tell.
latest="$GITHUB/download/v$version"
cp -r "$latest" "$work/good"
mkdir "$work/theirs"
make_package "$version" "$work/theirs" >/dev/null 2>&1
repo-add --quiet "$work/theirs/clippond.db.tar.gz" "$work/theirs/$package"
cp "$work/theirs/$package" "$work/theirs/clippond.db" "$latest/"
refuses "a changed package is refused" "invalid or corrupted package" pacman_here -Syyu
installed 0.0.1 || { echo "FAIL  the old version is gone"; exit 1; }
cp "$work/good/"* "$latest/"
rm -f "$work/root/var/cache/pacman/pkg/"*
passes "the system's update brings the new version" pacman_here -Syyu
installed "$version" || { echo "FAIL  it is not there"; exit 1; }
passes "and has nothing to do the next time" pacman_here -Syu
