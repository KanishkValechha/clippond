#!/bin/sh
# Everything that has to pass before a release, against the programs in the package.
#
#   scripts/test-linux.sh                 all of it, about twenty minutes
#   scripts/test-linux.sh unit e2e        only these parts
#
# Parts, in this order: package clippy unit hyprland cost simulation e2e update release
# A part that fails doesn't stop the others. What each said is in target/test-linux.
#
# Whatever needs a desktop gets a private one that nobody can see. No part uses the
# clipboard that people copy to, their profile, or any network but the loopback
# interface.
set -u
cd "$(dirname "$0")/.."

all="package clippy unit hyprland cost simulation e2e update release"
for part in "$@"; do
    case " $all " in
    *" $part "*) ;;
    *)
        echo "There is no part $part. There are: $all" >&2
        exit 2
        ;;
    esac
done
wanted=${*:-$all}
built="$PWD/target/package/release"
logs="$PWD/target/test-linux"
mkdir -p "$logs"
summary="$logs/summary.txt"
: >"$summary"

package() {
    sh scripts/package-arch.sh
}
clippy() {
    cargo clippy --workspace --all-targets --all-features -- -D warnings
}
unit() {
    cargo test --workspace --exclude clippond --all-features --no-fail-fast -- --test-threads=4 &&
        cargo test -p clippond --all-features --bins
}
# What talks to the desktop, once more on the one that most users have.
hyprland() {
    export DESKTOP=hyprland
    cargo test -p clippond-clipboard --all-features --no-fail-fast -- --test-threads=4 &&
        cargo test -p clippond-desktop --all-features --test linux_desktop
}
cost() {
    cargo test --release -p clippond-clipboard --features testing --test cost
}
simulation() {
    CLIPPOND_SIMS=${CLIPPOND_SIMS:-300} \
        cargo test --release -p clippond-core --all-features --test engine -- sim:: --nocapture
}
e2e() {
    export CLIPPOND_BIN="$built/clippond"
    CLIPPOND_DAEMON="$built/clippond-desktop" sh scripts/e2e.sh &&
        # Only the command line's own daemon does some of these.
        sh scripts/e2e.sh commands pasteboard-crash
}
update() {
    sh scripts/test-update.sh
}
release() {
    sh scripts/test-release.sh
}

failed=0
for part in $all; do
    case " $wanted " in *" $part "*) ;; *) continue ;; esac
    if [ "$part" = e2e ] && [ ! -x "$built/clippond-desktop" ]; then
        echo "FAIL  $part: nothing has been built. Add the part package." | tee -a "$summary"
        failed=1
        continue
    fi
    before=$(cut -d' ' -f1 /proc/loadavg)
    began=$(date +%s)
    if ($part) >"$logs/$part.log" 2>&1; then result="ok  "; else result=FAIL failed=1; fi
    printf '%s  %-10s %4s s   load %s before, %s after\n' "$result" "$part" \
        $(($(date +%s) - began)) "$before" "$(cut -d' ' -f1 /proc/loadavg)" | tee -a "$summary"
    if [ "$result" = FAIL ]; then
        grep -E '^error|FAILED|FAIL$|panicked at|OVER' "$logs/$part.log" | head -8 | sed 's/^/        /'
    fi
    grep -o '[a-z-]* *skipped: .*' "$logs/$part.log" | sed 's/^/        /' | tee -a "$summary"
done
echo "Details are in target/test-linux."
exit $failed
