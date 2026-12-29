"""What stands in for our releases on GitHub: a server on this computer, with throwaway keys.

It answers only this computer. `adb reverse` lets the emulator reach it at its own 127.0.0.1,
the only address to which the debug build talks without TLS.
"""

import os
import subprocess
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from computer import REPOSITORY
from phone import OUTPUT, SDK

PORT = 48754
HOME = f"http://127.0.0.1:{PORT}/"
NEW = "99.0.0"
FOLDER = Path(__file__).resolve().parents[1] / "app/build/update-test"
SIGN = REPOSITORY / "target/debug/clippond-sign"


class Releases:
    def __init__(self):
        self.files = {}
        # The files that `manner` is about.
        self.manner_for = ".apk"
        # What it was asked for, with the headers.
        self.requests = []
        # How it hands these out: "whole", "half" and then no more, "error", or "slow", which is half of it
        # and the rest after `go_on`.
        self.manner = "whole"
        self.go_on = threading.Event()
        # Another address, if it has nothing itself. GitHub does that with every file.
        self.leads_to = None

    def build(self):
        """Both versions, from the same code. The one to install first is what this returns."""
        FOLDER.mkdir(parents=True, exist_ok=True)
        run("cargo", "build", "-p", "clippond-update", "--features", "signing", "--bin", "clippond-sign")
        # The first is part of the app, so a new one each time would mean to build all again.
        for name in "updates.key", "theirs.key":
            if not (FOLDER / name).exists():
                run(SIGN, "new-key", FOLDER / name)
        looks_here = {"CLIPPOND_TEST_UPDATES": f"{HOME} {run(SIGN, 'public', FOLDER / 'updates.key')}"}
        for name, options in ("new", [f"-PtestVersion={NEW}"]), ("old", []):
            run("./gradlew", "-q", "assembleDebug", *options, cwd=REPOSITORY / "android", env=os.environ | looks_here)
            (OUTPUT / "debug/app-debug.apk").replace(FOLDER / f"{name}.apk")
        # Leaves the app as everybody else builds it.
        run("./gradlew", "-q", "assembleDebug", cwd=REPOSITORY / "android")
        self._sign_as_somebody_else()
        return FOLDER / "old.apk"

    def _sign_as_somebody_else(self):
        store, password = FOLDER / "theirs.jks", ["-storepass", "made-up"]
        if not store.exists():
            run("keytool", "-genkeypair", "-keystore", store, *password, "-keypass", "made-up", "-alias", "theirs",
                "-keyalg", "EC", "-validity", "2", "-dname", "CN=Clippond update test")
        tool = max((SDK / "build-tools").glob("*/apksigner"))
        run(tool, "sign", "--ks", store, "--ks-pass", "pass:made-up", "--out", FOLDER / "theirs.apk", FOLDER / "new.apk")

    def offer(self, version=NEW, apk="new.apk", key="updates.key", changed=False):
        """From now on this is the newest release."""
        self.manner = "whole"
        # A release has something for every system. Nobody fetches the others here.
        others = [f"{system}={REPOSITORY / 'Cargo.toml'}" for system in ("macos-aarch64", "linux-x86_64")]
        signed = run(SIGN, "release", FOLDER / key, HOME, version, "A test.",
                     f"android-aarch64={FOLDER / apk}=33", *others)
        content = bytearray((FOLDER / apk).read_bytes())
        if changed:
            content[len(content) // 2] ^= 1
        self.files = {
            "/latest/download/update.json": signed.encode(),
            f"/download/v{version}/{apk}": bytes(content),
        }

    def asked_for(self, what):
        return [path for path, _ in self.requests if path.endswith(what)]

    def start(self, phone):
        self.server = ThreadingHTTPServer(("127.0.0.1", PORT), handler_of(self))
        self.server.daemon_threads = True
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.connect(phone)

    def stop(self, phone):
        self.go_on.set()
        self.server.shutdown()
        self.server.server_close()
        self.disconnect(phone)

    def connect(self, phone):
        phone.adb("reverse", f"tcp:{PORT}", f"tcp:{PORT}")

    def disconnect(self, phone):
        phone.adb("reverse", "--remove", f"tcp:{PORT}", check=False)


def handler_of(releases):
    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            releases.requests.append((self.path, dict(self.headers)))
            content = releases.files.get(self.path)
            manner = releases.manner if self.path.endswith(releases.manner_for) else "whole"
            if content is None and releases.leads_to:
                self.send_response(302)
                self.send_header("Location", releases.leads_to)
                self.send_header("Content-Length", "0")
                return self.end_headers()
            if content is None or manner == "error":
                return self.send_error(404 if content is None else 500)
            self.send_response(200)
            self.send_header("Content-Length", str(len(content)))
            self.end_headers()
            half = len(content) if manner == "whole" else len(content) // 2
            try:
                self.wfile.write(content[:half])
                if manner == "slow":
                    releases.go_on.wait(60)
                    self.wfile.write(content[half:])
            except ConnectionError:
                pass  # The app has gone, which some tests want.

        def log_message(self, *args):
            pass

    return Handler


def run(*command, **options):
    done = subprocess.run(command, cwd=options.pop("cwd", REPOSITORY), capture_output=True, text=True, **options)
    if done.returncode:
        raise AssertionError(f"{command[0]}: {done.stdout[-3000:]}{done.stderr[-3000:]}")
    return done.stdout.strip()
