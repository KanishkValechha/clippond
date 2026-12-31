#!/bin/sh
# Builds the program as it ships and tests it as separate processes.
#
#   scripts/e2e.sh                 everything
#   scripts/e2e.sh crash vpn       only scenarios with these in their name
#   CLIPPOND_LOOP_SECS=600 CLIPPOND_RESULTS=results.json scripts/e2e.sh
#
# Set CLIPPOND_BIN to test another build, such as the one inside the app. The
# other variables are described in crates/clippond/tests/e2e/main.rs.
set -eu

# The tests run in another folder.
for name in CLIPPOND_BIN CLIPPOND_PROXY CLIPPOND_DAEMON CLIPPOND_OTHER_APP \
    CLIPPOND_OTHER_VERSION CLIPPOND_NEXT CLIPPOND_RESULTS; do
    eval "path=\${$name:-}"
    case $path in
    "" | /*) ;;
    *) export "$name=$PWD/$path" ;;
    esac
done
cd "$(dirname "$0")/.."

if [ -z "${CLIPPOND_BIN:-}" ]; then
    # The tests need features that don't ship, and building with them replaces
    # the program. So test a copy of the real one.
    cargo build --release -p clippond --bin clippond
    # The private desktop on Linux has a /tmp of its own.
    copy=$(mktemp -d "$PWD/target/e2e.XXXXXX")
    trap 'rm -rf "$copy"' EXIT
    trap 'exit 130' INT TERM
    cp target/release/clippond "$copy/"
    if [ "$(uname)" = Darwin ]; then
        cargo build --release -p clippond-clipboard --bin clippond-clipboard-helper
        cp target/release/clippond-clipboard-helper "$copy/"
    fi
    export CLIPPOND_BIN="$copy/clippond"
fi
cargo build --release -p clippond-clipboard --features testing --bin clippond-other-app
cargo test --release -p clippond --features testing --test e2e -- "$@"
