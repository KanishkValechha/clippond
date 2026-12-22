#!/bin/sh
# Builds the program as it ships and tests it as separate processes.
#
#   scripts/e2e.sh                 everything
#   scripts/e2e.sh crash vpn       only scenarios with these in their name
#   CLIPSYNC_LOOP_SECS=600 CLIPSYNC_RESULTS=results.json scripts/e2e.sh
#
# Set CLIPSYNC_BIN to test another build, such as the one inside the app. The
# other variables are described in crates/clipsync/tests/e2e/main.rs.
set -eu

# The tests run in another folder.
for name in CLIPSYNC_BIN CLIPSYNC_PROXY CLIPSYNC_DAEMON CLIPSYNC_OTHER_APP CLIPSYNC_RESULTS; do
    eval "path=\${$name:-}"
    case $path in
    "" | /*) ;;
    *) export "$name=$PWD/$path" ;;
    esac
done
cd "$(dirname "$0")/.."

if [ -z "${CLIPSYNC_BIN:-}" ]; then
    # The tests need features that don't ship, and building with them replaces
    # the program. So test a copy of the real one.
    cargo build --release -p clipsync --bin clipsync
    cargo build --release -p clipsync-clipboard --bin clipsync-clipboard-helper
    copy=$(mktemp -d)
    trap 'rm -rf "$copy"' EXIT
    trap 'exit 130' INT TERM
    cp target/release/clipsync target/release/clipsync-clipboard-helper "$copy/"
    export CLIPSYNC_BIN="$copy/clipsync"
fi
cargo build --release -p clipsync-clipboard --features testing --bin clipsync-other-app
cargo test --release -p clipsync --features testing --test e2e -- "$@"
