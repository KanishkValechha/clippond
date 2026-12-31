"""The emulator, driven with adb. It never touches a real phone."""

import base64
import json
import os
import re
import shlex
import struct
import subprocess
import time
import xml.etree.ElementTree as ElementTree
from contextlib import contextmanager
from pathlib import Path

from wait import until

SDK = Path(os.environ["ANDROID_HOME"])
SERIAL = "emulator-5584"
OUTPUT = Path(__file__).resolve().parents[1] / "app/build/outputs/apk"
PROBE = Path(__file__).resolve().parents[1] / "probe/build/outputs/apk/debug/probe-debug.apk"


class Phone:
    def __init__(self, release=False, avd="clippond"):
        self.avd = avd
        self.package = "app.clippond" if release else "app.clippond.debug"
        self.apk = OUTPUT / ("release/app-release.apk" if release else "debug/app-debug.apk")
        self.emulator = None
        self.screenshots = None

    def start(self, *options):
        """Without a window, on a port that no other emulator takes by itself."""
        command = [SDK / "emulator/emulator", "-avd", self.avd, "-port", SERIAL.split("-")[1],
                   "-no-window", "-no-audio", "-no-boot-anim", "-no-snapshot-save", "-memory", "1536", "-cores", "3",
                   "-gpu", "swiftshader_indirect", "-no-metrics", *options]
        self.emulator = subprocess.Popen(command, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.adb("wait-for-device", limit=120)
        until("the emulator is up", 180, lambda: self.shell("getprop sys.boot_completed", check=False) == "1")
        assert self.shell("getprop ro.boot.qemu") == "1", "this is not an emulator"
        for scale in "window_animation_scale", "transition_animation_scale", "animator_duration_scale":
            self.shell(f"settings put global {scale} 0")
        # Android leaves an app alone that crashes twice in two minutes, and some tests make it crash.
        self.shell("settings put global activity_manager_constants min_crash_interval=1000")
        self.shell("svc power stayon true; input keyevent WAKEUP; wm dismiss-keyguard")
        # A run that was stopped halfway may have left it on. Android can also remember to keep Wi-Fi on in it.
        self.shell("cmd connectivity airplane-mode disable; settings put secure wifi_apm_state 0")

    def stop(self):
        if self.emulator:
            self.adb("emu", "kill", check=False)
            self.emulator.wait(60)

    def install(self, *options):
        """As if for the first time."""
        for package in "app.clippond", "app.clippond.debug", "app.clippond.probe":
            self.adb("uninstall", package, check=False)
        self.adb("install", "-g", str(PROBE), limit=60)
        self.adb("install", *options, str(self.apk), limit=120)

    def adb(self, *args, check=True, limit=30, text=True):
        done = subprocess.run([SDK / "platform-tools/adb", "-s", SERIAL, *args],
                              capture_output=True, text=text, timeout=limit)
        if check and done.returncode:
            raise AssertionError(f"adb {args[0]}: {done.stdout}{done.stderr}")
        return done.stdout.strip() if text else done.stdout

    def shell(self, command, **options):
        return self.adb("shell", command, **options)

    def restart(self):
        """Off and on again. With "adb reboot" the emulator grows to more than 5 GB."""
        self.shell("reboot -p", check=False)
        self.emulator.wait(60)
        self.start("-no-snapshot-load")

    def log(self):
        """What the app said last. It logs no content."""
        return self.shell("logcat -d -s Clippond AndroidRuntime:E", check=False)

    # The clipboard

    def _probe(self, what, **options):
        asked = "".join(f" -e {name} {shlex.quote(value)}" for name, value in options.items())
        said = self.shell(f"am instrument -w -r -e do {what}{asked} app.clippond.probe/.ClipboardProbe")
        assert "INSTRUMENTATION_CODE: -1" in said, said
        return said

    def clipboard(self):
        clip = re.search(r"INSTRUMENTATION_RESULT: clip=(\S+)", self._probe("read"))
        return json.loads(base64.b64decode(clip[1]))

    def copy(self, text, sensitive=False):
        """As if the user copied it in some app."""
        encoded = base64.b64encode(text.encode()).decode()
        self._probe("text", text=encoded, **({"sensitive": "true"} if sensitive else {}))

    def copy_picture(self, uri):
        self._probe("picture", uri=uri)

    @contextmanager
    def picture(self):
        """One in the gallery, as its URI and size."""
        self.shell("mkdir -p /sdcard/Pictures; screencap -p /sdcard/Pictures/clippond-test.png")
        size = int(self.shell("stat -c %s /sdcard/Pictures/clippond-test.png"))
        self.shell("content call --method scan_file --uri content://media --arg /sdcard/Pictures/clippond-test.png")
        row = until("the picture is in the gallery", 10, lambda: self.shell(
            "content query --uri content://media/external/images/media --projection _id "
            "--where \"_display_name='clippond-test.png'\""))
        uri = "content://media/external/images/media/" + row.split("_id=")[1].split()[0]
        yield uri, size
        self.shell(f"content delete --uri {uri}")

    def has_text(self, text, limit=10):
        return until("the phone has it", limit, lambda: self.clipboard().get("text") == text)

    # The app

    def activity(self, *args):
        self.shell("am start -W " + " ".join(shlex.quote(a) for a in args))

    def open(self):
        self.activity("-n", f"{self.package}/app.clippond.MainActivity")

    def pid(self):
        return self.shell(f"pidof {self.package}", check=False)

    def version(self):
        return re.search(r"versionName=(\S+)", self.shell(f"dumpsys package {self.package}"))[1]

    def jobs(self):
        """The IDs of what Android has planned for the app."""
        listed = self.shell(f"dumpsys jobscheduler {self.package}")
        return {int(id) for id in re.findall(rf"JOB #u0a\d+/(\d+): \S+ {re.escape(self.package)}/", listed)}

    def notification(self, channel="connection"):
        """The title of our notification of this kind, or None."""
        listed = self.shell("dumpsys notification --noredact")
        for record in listed.split("NotificationRecord(")[1:]:
            first = record.splitlines()[0]
            title = re.search(r"android\.title=String \((.*)\)", record)
            # Android puts two of an app into a group, whose own notification has no title.
            if f"pkg={self.package} " in first and f"channel={channel} " in first and title:
                return title[1].translate(ISOLATES)
        return None

    # The screen

    def nodes(self):
        dump = self.adb("exec-out", "uiautomator dump /dev/tty", check=False)
        end = dump.rfind("</hierarchy>")
        if end < 0:
            return []
        return list(ElementTree.fromstring(dump[dump.index("<?xml"):end] + "</hierarchy>").iter("node"))

    def texts(self):
        said = (n.get("text") or n.get("content-desc") for n in self.nodes())
        return [s.translate(ISOLATES) for s in said if s]

    def find(self, text):
        """Where it is on the screen: left, top, right, bottom."""
        for node in self.nodes():
            if text in (node.get("text").translate(ISOLATES), node.get("content-desc").translate(ISOLATES)):
                return tuple(map(int, re.findall(r"\d+", node.get("bounds"))))
        return None

    def sees(self, text, limit=10):
        return until(f"the phone shows “{text}”", limit, lambda: self.find(text))

    def tap(self, text, limit=10):
        left, top, right, bottom = until(f"“{text}” is there to tap", limit, lambda: self.find(text))
        self.shell(f"input tap {(left + right) // 2} {(top + bottom) // 2}")

    def screenshot(self, name):
        if self.screenshots:
            time.sleep(0.5)
            (self.screenshots / f"{name}.png").write_bytes(self.adb("exec-out", "screencap -p", text=False))

    def screenshots_of(self, name):
        """The same by day and by night."""
        if self.screenshots:
            self.screenshot(name)
            self.shell("cmd uimode night yes")
            time.sleep(1)
            self.screenshot(f"{name}-dark")
            self.shell("cmd uimode night no")
            time.sleep(1)

    def left_edge(self):
        """The colours down the left side of the screen, the last one first."""
        screen = self.adb("exec-out", "screencap", text=False)
        width, height = struct.unpack("<II", screen[:8])
        rows = screen[-width * height * 4:]
        return [rows[y * width * 4:][:3] for y in reversed(range(height))]


# Names are wrapped in these, so that they can't garble the text around them.
ISOLATES = {0x2068: None, 0x2069: None}
