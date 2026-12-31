#!/usr/bin/env python3
"""Measures the release build's keyboard on a running emulator, beside the one that came with it.

    ./gradlew assembleRelease :probe:assembleDebug
    e2e/measure.py <serial of the emulator>

Numbers from an emulator say little about a phone, but both keyboards run on the same one.
"""

import re
import statistics
import sys
import time

import phone as phones
import updates
from keys import Keys

GBOARD = "com.google.android.inputmethod.latin/com.android.inputmethod.latin.LatinIME"
TEXT = "the quick brown fox jumps over a lazy dog and then it sleeps "


def main():
    phones.SERIAL = sys.argv[1]
    phone = phones.Phone(release=True)
    assert phone.shell("getprop ro.boot.qemu") == "1", "this is not an emulator"
    updates.nobody_looks(phone)
    keys = Keys(phone)
    before = phone.shell("settings get secure default_input_method")
    keys.turn_on()
    ours = phone.shell("settings get secure default_input_method")
    keys.field("text")
    letters = keys.places()
    space = next(place for name, place in letters.items() if name.startswith("space"))
    taps = ";".join(f"{x},{y}" for x, y in (space if c == " " else letters[c] for c in TEXT))
    try:
        for service in ours, GBOARD, ours, GBOARD:
            package = service.split("/")[0]
            phone.shell(f"ime enable {service}; ime set {service}")
            keys.field("text") if service == ours else phone.shell(
                "am force-stop app.clippond.probe; am start -W -n app.clippond.probe/.FieldActivity -e kind text")
            time.sleep(3)
            print(package)
            # Both have letters in nearly the same places, so the same touches do for both.
            tell("a letter is in the field", probe(phone, f"-e do type -e keys '{taps}'"))
            tell("the keyboard shows", probe(phone, "-e do show -e times 12"))
            memory = phone.shell(f"dumpsys meminfo {package}")
            for name in "TOTAL PSS", "TOTAL RSS":
                kilobytes = int(re.search(name + r":\s+(\d+)", memory)[1])
                print(f"  {name.lower()}: {kilobytes / 1024:.0f} MB")
    finally:
        phone.shell(f"ime set {before}")


def probe(phone, asked):
    said = phone.shell(f"am instrument -w -r {asked} app.clippond.probe/.SpeedProbe", limit=90)
    found = re.search(r"INSTRUMENTATION_RESULT: ms=(.*)", said)
    assert found, said
    return [float(ms) for ms in found[1].split()]


def tell(what, ms):
    ms.sort()
    print(f"  {what}: median {statistics.median(ms):.0f} ms, 95% within {ms[int(len(ms) * 0.95) - 1]:.0f} ms, "
          f"longest {ms[-1]:.0f} ms")


if __name__ == "__main__":
    main()
