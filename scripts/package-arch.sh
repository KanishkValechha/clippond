#!/bin/sh
# Builds a package for Arch Linux and what is based on it, such as Omarchy, and puts
# it into dist/, with the two lists that pacman wants from a repository that has it.
# Nothing is installed. The last line says how to do that.
set -eu
cd "$(dirname "$0")/.."
root=$PWD

if [ -n "${CLIPPOND_TEST_UPDATES:-}" ]; then
    echo "CLIPPOND_TEST_UPDATES is set, and an app that is built with it is nobody's." >&2
    exit 1
fi
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
# The name of whoever builds it would be in the program, dozens of times. The flags
# keep it out. They need a folder of their own, or every other build would start over.
export CARGO_TARGET_DIR="$root/target/package"
separator=$(printf '\037')
flags="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
flags="$flags$separator--remap-path-prefix=$root=/clippond"
packages="-p clippond-desktop -p clippond"
# What Omarchy's stable channel has. The package doesn't ask for it, as pacman would
# then stop a whole system update where glibc is older. So raise this only once
# Omarchy has a newer one.
newest_glibc=2.44
CARGO_ENCODED_RUSTFLAGS="$flags" \
    "${CARGO:-cargo}" build --release --locked $packages --bins
for program in clippond-desktop clippond; do
    if strings -a "$CARGO_TARGET_DIR/release/$program" | grep -q "$HOME"; then
        echo "The path of your home folder is in $program" >&2
        exit 1
    fi
    needed=$(objdump -T "$CARGO_TARGET_DIR/release/$program" |
        sed -n 's/.*(GLIBC_\([0-9.]*\)).*/\1/p' | sort -Vu | tail -1)
    if [ "$(printf '%s\n' "$needed" $newest_glibc | sort -V | tail -1)" != $newest_glibc ]; then
        echo "$program needs glibc $needed, which not everybody has yet" >&2
        exit 1
    fi
done

work=$(mktemp -d /tmp/clippond-package.XXXXXX)
trap 'rm -rf "$work"' EXIT
cp "$CARGO_TARGET_DIR/release/clippond-desktop" "$CARGO_TARGET_DIR/release/clippond" "$work/"
cp crates/clippond-desktop/assets/icon.svg LICENSE "$work/"
sh scripts/licences.sh $packages >"$work/LICENCES.txt"

cat >"$work/app.clippond.desktop" <<'END_OF_ENTRY'
[Desktop Entry]
Type=Application
Name=Clippond
Comment=Copy on one device, paste on another
Exec=clippond-desktop %u
Icon=app.clippond
Terminal=false
StartupNotify=false
Categories=Utility;
Keywords=clipboard;copy;paste;
MimeType=x-scheme-handler/clippond;
END_OF_ENTRY

# Allows nothing by itself. It gives "ufw allow clippond" a meaning.
cat >"$work/clippond.ufw" <<'END_OF_RULES'
[clippond]
title=Clippond
description=Lets your other devices reach Clippond
ports=48653/tcp
END_OF_RULES

cat >"$work/PKGBUILD" <<END_OF_BUILD
pkgname=clippond
pkgver=$version
pkgrel=1
pkgdesc="A universal clipboard: copy on one device, paste on another"
arch=($(uname -m))
url="https://github.com/KanishkValechha/clippond"
license=(MIT)
depends=(glibc hicolor-icon-theme libgcc libxkbcommon vulkan-driver vulkan-icd-loader)
optdepends=("inter-font: for the popup, where the desktop's own font has no bold letters"
            "xdg-utils: to open the licences from the settings")
options=(!strip !debug)
END_OF_BUILD
cat >>"$work/PKGBUILD" <<'END_OF_BUILD'
package() {
    cd "$startdir"
    install -Dm755 clippond-desktop clippond -t "$pkgdir/usr/bin"
    install -Dm644 app.clippond.desktop -t "$pkgdir/usr/share/applications"
    install -Dm644 icon.svg "$pkgdir/usr/share/icons/hicolor/scalable/apps/app.clippond.svg"
    install -Dm644 LICENSE LICENCES.txt -t "$pkgdir/usr/share/licenses/clippond"
    install -Dm644 clippond.ufw "$pkgdir/etc/ufw/applications.d/clippond"
}
END_OF_BUILD

mkdir -p dist
(cd "$work" && BUILDDIR="$work" PKGDEST="$root/dist" SRCDEST="$work" LOGDEST="$work" \
    PACKAGER="Clippond" makepkg --force --nodeps --noconfirm)
package=$(cd "$work" && PKGDEST="$root/dist" makepkg --packagelist)
repo-add --quiet "$work/clippond.db.tar.gz" "$package"
# Those are links, and only files can be attached to a release.
cp "$work/clippond.db" "$work/clippond.files" dist/
echo "To install it: sudo pacman -U '$package'"
