#!/bin/sh
# Prints the licences of everything that is in the program: Clippond's own, those of
# the libraries that Cargo builds into it, and those of Rust's standard library.
#
#     scripts/licences.sh -p <package>...     the packages that are built, as for Cargo
#
# The packaging scripts call it for every build, so it never has to be brought up to
# date by hand. The texts come from the files that each library is published with. For
# the few that come without one, or that leave something out, there is a text in
# scripts/licences/, named after the library or its repository. Without any text, this
# fails. To look at another system's list, set CARGO_BUILD_TARGET, as for Cargo.
set -eu
cd "$(dirname "$0")/.."
# Some texts are not UTF-8, and macOS would refuse to read them.
export LC_ALL=C

rustc=${RUSTC:-rustc}
target=${CARGO_BUILD_TARGET:-$("$rustc" -vV | sed -n 's/^host: //p')}
rust=$("$rustc" --print sysroot)
crates=${CARGO_HOME:-$HOME/.cargo}/registry/src

work=$(mktemp -d "${TMPDIR:-/tmp}/clippond-licences.XXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir "$work/texts" "$work/users"

fail() {
    echo "licences.sh: $1" >&2
    exit 1
}

# Keeps the text from the input, and who uses it. Many libraries have the same text,
# and it is printed only once. Line breaks and spaces make no difference.
keep() {
    tr -d '\r' | sed 's/[[:space:]]*$//' >"$work/text"
    sum=$(tr -s '[:space:]' ' ' <"$work/text" | cksum | tr ' ' '-')
    if [ ! -e "$work/texts/$sum" ]; then
        mv "$work/text" "$work/texts/$sum"
        echo "$sum" >>"$work/order"
    fi
    grep -qxF "$1" "$work/users/$sum" 2>/dev/null || echo "$1" >>"$work/users/$sum"
}

# The files in a library's folder that hold licences and notices. What is only there
# for its tests, examples and documentation isn't in the program.
licence_files() {
    (cd "$1" && find . \( -name tests -o -name examples -o -name benches -o -name fonts \
        -o -name '.?*' \) -prune -o -type f \( -iname 'licen[cs]e*' -o -iname 'copying*' \
        -o -iname 'copyright*' -o -iname 'notice*' -o -iname 'unlicen[cs]e*' \
        -o -iname 'third*party*' -o -name FTL.TXT -o -path '*/LICENSES/*' \) \
        ! -name '*.rs' ! -name '*.html' -print) | sort
}

# Keeps the texts in a folder. Where a library offers a choice, Clippond takes MIT if
# it can, and never the GPL. The texts of the others would only say what isn't so.
# It gets the library's name, its licence as Cargo has it, and the folder.
keep_folder() {
    licence_files "$3" >"$work/files"
    skip=
    case $2 in
    *" AND "*) ;;
    *" OR "* | */*)
        skip=gpl
        if grep -qi '^\./[^/]*mit[^/]*$' "$work/files"; then
            skip='gpl|apache|zlib|bsd|boost|cc0|unlicen'
        fi
        ;;
    esac
    found=
    while read -r file; do
        if [ "$skip" ] && basename "$file" | grep -qiE "$skip"; then
            continue
        fi
        keep "$1" <"$3/$file"
        found=yes
    done <"$work/files"
}

# Wayland's protocols say who wrote them inside of each file.
keep_protocols() {
    find "$2" -name '*.xml' -print | sort >"$work/files"
    while read -r file; do
        awk '
            /<copyright>/ { on = 1; sub(/.*<copyright>/, "") }
            on { end = sub(/<\/copyright>.*/, ""); gsub(/<!\[CDATA\[|\]\]>/, "")
                 sub(/^[ \t]+/, ""); print }
            end { exit }
        ' "$file" >"$work/notice"
        [ ! -s "$work/notice" ] || keep "$1, $(basename "$file")" <"$work/notice"
    done <"$work/files"
}

# Rust comes with a page of notices. This turns the part from one heading to the next
# into files, one for each text, with the characters that HTML spells differently.
unpack() {
    awk -v name="$1" -v folder="$2" '
        function plain(s) {
            gsub(/&#60;|&lt;/, "<", s); gsub(/&#62;|&gt;/, ">", s)
            gsub(/&#34;|&quot;/, "\"", s); gsub(/&#39;|&#x27;/, "\047", s)
            gsub(/&#38;|&amp;/, "\\&", s)
            return s
        }
        /<h3>/ {
            title = $0; sub(/.*<h3>[^ ]* /, "", title); sub(/<\/h3>.*/, "", title)
            on = substr(title, 1, length(name) + 1) == name "-" \
                && substr(title, length(name) + 2) ~ /^[0-9]/
        }
        !on { next }
        /<b>License:<\/b>/ {
            s = $0; sub(/.*<\/b> */, "", s); sub(/<\/p>.*/, "", s); print s
        }
        /<summary><code>/ {
            file = $0; sub(/.*<summary><code>/, "", file); sub(/<\/code>.*/, "", file)
            gsub(/\//, "_", file); file = folder "/" file "." (++count)
        }
        /<pre>/ { text = 1; sub(/.*<pre>/, "") }
        text { end = sub(/<\/pre>.*/, ""); print plain($0) >file }
        end { close(file); text = 0; end = 0 }
    ' "$3" | sort -u
}

"${CARGO:-cargo}" tree --locked --target "$target" -e normal,no-proc-macro \
    --prefix none -f '{p}|{l}|{r}' "$@" >"$work/tree"
sed -e 's/ (\*)$//' -e '/^clippond/d' -e '/^$/d' "$work/tree" | sort -u >"$work/libraries"
[ -s "$work/libraries" ] || fail "Cargo names no libraries for $target"

while IFS='|' read -r library licence repository; do
    name=${library%% v*} version=${library##* v}
    folder=$(ls -d "$crates"/*/"$name-$version" 2>/dev/null | head -1)
    [ -d "$folder" ] || fail "the source of $library isn't in $crates"
    keep_folder "$name $version" "$licence" "$folder"
    keep_protocols "$name $version" "$folder"
    repository=${repository%/} repository=${repository%.git}
    for extra in "$name" "${repository##*/}"; do
        [ "$extra" ] && [ -f "scripts/licences/$extra.txt" ] || continue
        keep "$name $version" <"scripts/licences/$extra.txt"
        found=yes
        break
    done
    [ "$found" ] || fail "$library ($licence) comes without a licence text. Look for \
it at ${repository:-its repository} and put it into scripts/licences/$name.txt"
    printf '%s %s\n    %s\n' "$name" "$version" "$licence" >>"$work/list"
    [ -z "$repository" ] || echo "    $repository" >>"$work/list"
done <"$work/libraries"

# The standard library is made of Rust's own files and of a few libraries. Which ones
# can be told from the folder that programs are linked with.
# rustup has all of its notices in one folder, and Arch's own package in two.
of_rust() {
    for place in "doc/rust/$1" "doc/rustc/$1" "licenses/rust/$1.rustc"; do
        [ ! -e "$rust/share/$place" ] || { echo "$rust/share/$place" && return; }
    done
    fail "this Rust has no $1. Use one from https://rustup.rs"
}
library_page=$(of_rust COPYRIGHT-library.html)
whole_page=$(of_rust COPYRIGHT.html)
rust_texts=$(of_rust licenses)
[ -d "$rust/lib/rustlib/$target/lib" ] || fail "this Rust can't build for $target"
standard="Rust's standard library"
awk '
    /id="in-tree-files"/ { on = 1; next }
    /id="out-of-tree/ { exit }
    on { gsub(/<[^>]*>/, ""); gsub(/^[ \t]+/, "") }
    on && NF { if (/^File\/Directory/) print ""; print }
' "$library_page" >"$work/in-tree"
[ -s "$work/in-tree" ] || fail "$library_page looks different now"
keep "$standard" <"$work/in-tree"
for file in "$rust_texts"/*.txt; do
    plain=$(basename "$file" .txt)
    ! grep '^License:' "$work/in-tree" | grep -qwF -e "$plain" || keep "$standard" <"$file"
done
ls "$rust/lib/rustlib/$target/lib" | sed -n 's/^lib\(.*\)-[0-9a-f]*\.rlib$/\1/p' |
    grep -vE -e '^(std|rustc_std|panic_)' -e '^(alloc|core|getopts|proc_macro)$' \
        -e '^(profiler_builtins|compiler_builtins|sysroot|test|unwind)$' >"$work/parts"
while read -r part; do
    found=
    for page in "$library_page" "$whole_page"; do
        for name in "$part" "$(echo "$part" | tr _ -)"; do
            rm -rf "$work/part" && mkdir "$work/part"
            licence=$(unpack "$name" "$work/part" "$page" | head -1)
            [ -z "$licence" ] || keep_folder "$name in $standard" "$licence" "$work/part"
            [ -z "$found" ] || break 2
        done
    done
    [ "$found" ] || fail "Rust has no licence text for $part"
done <"$work/parts"

cat <<END_OF_TEXT
Clippond is made with the work of many other people. This is its own licence, then a
list of the libraries in it, and then their licences and notices.

$(cat LICENSE)


The libraries
=============

These are in Clippond for $target. Where a library offers several
licences, Clippond uses MIT if that is one of them, and never the GPL. The source of each
is at the address below it, and at https://crates.io/crates/ followed by its name.

$(cat "$work/list")
$standard
    Apache-2.0 OR MIT, and those of its parts
    https://github.com/rust-lang/rust


The licences and notices
========================
END_OF_TEXT
while read -r sum; do
    printf '\n\n------------------------------------------------------------------------\n'
    echo "For:"
    sed 's/^/    /' "$work/users/$sum"
    echo
    # Without the empty lines around it.
    awk 'NF { while (gap-- > 0 && seen) print ""; gap = 0; seen = 1; print; next }
         { gap++ }' "$work/texts/$sum"
done <"$work/order"
