#!/usr/bin/env python3
"""Runs the app on an emulator against a real daemon, the way a person would use both.

    ./gradlew assembleDebug && cargo build -p clippond
    e2e/run.py [--release] [--screenshots <folder>] [<test> ...]

It needs the emulator image named in AGENTS.md. `keyboard` stands for all of the keyboard's tests, and `update`
for those that replace the app by a newer version, which builds both. Without a name all but the updates run.
All content is made up.
"""

import argparse
import sys
import time
import traceback
from pathlib import Path

import keyboard
import tests
import updates
from computer import Computer
from phone import Phone


def main():
    everything = tests.ALL + keyboard.ALL
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("--release", action="store_true", help="test the release build")
    parser.add_argument("--screenshots", type=Path, help="keep pictures of the screens here")
    parser.add_argument("--avd", default="clippond", help="another emulator image, for another Android")
    parser.add_argument("only", nargs="*", help=", ".join(t.__name__ for t in everything + tests.SLOW + updates.ALL))
    options = parser.parse_args()

    phone = Phone(options.release, options.avd)
    phone.screenshots = options.screenshots
    if options.screenshots:
        options.screenshots.mkdir(parents=True, exist_ok=True)
    mac = Computer("Test Mac", 48753)
    failed = []
    chosen = [t for t in everything + tests.SLOW + updates.ALL if t.__name__ in options.only] or everything
    if "keyboard" in options.only:
        chosen = keyboard.ALL
    if "update" in options.only:
        chosen = updates.ALL
    updating = chosen[0] in updates.ALL
    if updating:
        phone.apk = updates.github.build()
    try:
        phone.start()
        phone.install(*(updates.INSTALLED_BY_ANOTHER if updating else []))
        if not updating:
            updates.nobody_looks(phone)
        # Every other test needs the pair that this one makes, and those of the keyboard need it turned on.
        first = [tests.pair_by_link]
        if chosen[0] in keyboard.ALL:
            first += [keyboard.keyboard_is_set_up]
        if updating:
            updates.github.start(phone)
            first += [updates.phone_has_something_to_lose, *updates.ALL[:2]]
        for test in dict.fromkeys([*first, *chosen]):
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
        if updating:
            updates.github.stop(phone)
        phone.stop()
        mac.close()
    print("failed: " + ", ".join(failed) if failed else "all passed")
    sys.exit(bool(failed))


if __name__ == "__main__":
    main()
