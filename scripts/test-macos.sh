#!/bin/sh
# Everything that has to pass before a release, against dist/Clip Sync.app.
#
#   scripts/test-macos.sh                 all of it, about ten minutes
#   scripts/test-macos.sh unit e2e        only these parts
#
# Parts, in this order: bundle clippy unit accessibility cost simulation e2e
# A part that fails doesn't stop the others. What each said is in target/test-macos.
#
# "accessibility" puts an icon in the menu bar for a few seconds at a time. No
# window can be seen, and nothing takes the keyboard. No part uses the clipboard
# that people copy to, their profile, or any network but the loopback interface.
set -u
cd "$(dirname "$0")/.."

all="bundle clippy unit accessibility cost simulation e2e"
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
app="$PWD/dist/Clip Sync.app/Contents/MacOS/Clip Sync"
logs="$PWD/target/test-macos"
mkdir -p "$logs"
summary="$logs/summary.txt"
: >"$summary"

bundle() {
    sh scripts/bundle-macos.sh &&
        codesign --verify --strict --deep "dist/Clip Sync.app" &&
        codesign -d --verbose=2 "$app" 2>&1 | grep -q 'flags=.*runtime' &&
        plutil -p "dist/Clip Sync.app/Contents/Info.plist" | grep -q '"MallocLargeCache" => "0"'
}
clippy() {
    cargo clippy --workspace --all-targets --all-features -- -D warnings
}
unit() {
    cargo test --workspace --exclude clipsync --all-features --no-fail-fast &&
        cargo test -p clipsync --all-features --bins
}
accessibility() {
    cargo build -p clipsync-clipboard --features testing --bins &&
        CLIPSYNC_APP="$app" cargo test -p clipsync-desktop --no-fail-fast --test by_accessibility --test start \
            -- --include-ignored --nocapture --test-threads=1
}
cost() {
    cargo test --release -p clipsync-clipboard --features testing --test cost
}
simulation() {
    CLIPSYNC_SIMS=${CLIPSYNC_SIMS:-300} \
        cargo test --release -p clipsync-core --all-features --test engine -- sim:: --nocapture
}
e2e() {
    CLIPSYNC_DAEMON="$app" CLIPSYNC_DAEMON_ARGS=--no-window sh scripts/e2e.sh
}

load() { sysctl -n vm.loadavg | tr -d '{}' | awk '{print $1}'; }

failed=0
for part in $all; do
    case " $wanted " in *" $part "*) ;; *) continue ;; esac
    case $part in accessibility | e2e)
        if [ ! -x "$app" ]; then
            echo "FAIL  $part: there is no dist/Clip Sync.app. Add the part bundle." | tee -a "$summary"
            failed=1
            continue
        fi
        ;;
    esac
    before=$(load)
    began=$(date +%s)
    if ($part) >"$logs/$part.log" 2>&1; then result="ok  "; else result=FAIL failed=1; fi
    printf '%s  %-13s %4s s   load %s before, %s after\n' \
        "$result" "$part" $(($(date +%s) - began)) "$before" "$(load)" | tee -a "$summary"
    if [ "$result" = FAIL ]; then
        grep -E '^error|FAILED|FAIL$|panicked at|OVER' "$logs/$part.log" | head -8 | sed 's/^/        /'
    fi
done
echo "Details are in target/test-macos."
exit $failed
