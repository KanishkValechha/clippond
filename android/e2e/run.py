#!/usr/bin/env python3
"""Runs the app on an emulator against a real daemon, the way a person would use both.

    ./gradlew assembleDebug && cargo build -p clippond
    e2e/run.py [--release] [--screenshots <folder>] [<test> ...]

It needs the emulator image named in AGENTS.md. All content is made up.
"""

import argparse
import sys
import time
import traceback
from pathlib import Path

import tests
from computer import Computer
from phone import Phone


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("--release", action="store_true", help="test the release build")
    parser.add_argument("--screenshots", type=Path, help="keep pictures of the screens here")
    parser.add_argument("only", nargs="*", help=", ".join(t.__name__ for t in tests.ALL + tests.SLOW))
    options = parser.parse_args()

    phone = Phone(options.release)
    phone.screenshots = options.screenshots
    if options.screenshots:
        options.screenshots.mkdir(parents=True, exist_ok=True)
    mac = Computer("Test Mac", 48753)
    failed = []
    try:
        phone.start()
        phone.install()
        # Every other test needs the pair that this one makes.
        chosen = [t for t in tests.ALL + tests.SLOW if t.__name__ in options.only] or tests.ALL
        for test in dict.fromkeys([tests.pair_by_link, *chosen]):
            print(test.__name__, flush=True)
            started = time.monotonic()
            try:
                test(phone, mac)
                print(f"  passed in {time.monotonic() - started:.0f} s", flush=True)
            except Exception:
                traceback.print_exc()
                print("  FAILED. On the screen:", phone.texts(), flush=True)
                print(phone.log(), flush=True)
                phone.screenshot(f"failed-{test.__name__}")
                failed.append(test.__name__)
                if test is tests.pair_by_link:
                    break
    finally:
        phone.stop()
        mac.close()
    print("failed: " + ", ".join(failed) if failed else "all passed")
    sys.exit(bool(failed))


if __name__ == "__main__":
    main()
