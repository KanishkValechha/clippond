"""A computer: the headless daemon with a pretend clipboard and a throwaway profile."""

import json
import socket
import subprocess
import tempfile
from pathlib import Path

from wait import until

REPOSITORY = Path(__file__).resolve().parents[2]
BINARY = REPOSITORY / "target/debug/clippond"


class Computer:
    def __init__(self, name, port):
        self.name = name
        self.port = port
        # Short, as the path of a socket has to fit in 104 bytes.
        self.folder = tempfile.TemporaryDirectory(prefix="clippond-e2e-", dir="/tmp")
        self.start()

    def start(self):
        # Only the emulator can reach this: its 10.0.2.2 is our 127.0.0.1.
        command = [
            BINARY, "--profile", self.folder.name, "daemon", "--fake-clipboard", "--no-mdns",
            "--name", self.name, "--bind", "127.0.0.1", "--port", str(self.port),
            "--advertise", f"10.0.2.2:{self.port}",
        ]
        self.process = subprocess.Popen(command, stdout=subprocess.PIPE, text=True)
        self.process.stdout.readline()

    def kill(self):
        """As a crash or a lost network would: it doesn't say goodbye."""
        self.process.kill()
        self.process.wait()

    def close(self):
        self.kill()
        self.folder.cleanup()

    def ask(self, request):
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(10)
            s.connect(str(Path(self.folder.name).resolve() / "control.sock"))
            s.sendall(json.dumps(request).encode() + b"\n")
            reply = json.loads(s.makefile().readline())
        if isinstance(reply, dict) and "error" in reply:
            raise AssertionError(reply["error"])
        return reply

    def view(self):
        return self.ask("view")["view"]

    def copy_text(self, text):
        return self.ask({"fake": {"copy_text": text}})["contents"]

    def copy_noise(self, size, png):
        return self.ask({"fake": {"copy_noise": {"png": png, "bytes": size, "seed": 1}}})["contents"]

    def clipboard(self):
        return self.ask({"fake": "contents"})["contents"]

    def phone(self):
        """The one paired device, or None."""
        devices = self.view()["devices"]
        return devices[0] if devices else None

    def phone_is(self, state, limit=15):
        return until(f"{self.name} has the phone as {state}", limit,
                     lambda: (self.phone() or {}).get("state") == state)

    def pairing(self):
        """Shows a code until closed. Gives the process, the link and the code."""
        shown = subprocess.Popen([BINARY, "--profile", self.folder.name, "pair"],
                                 stdout=subprocess.PIPE, text=True)
        link = code = None
        while not (link and code):
            line = shown.stdout.readline()
            assert line, "the pairing window closed"
            if "clippond://" in line:
                link = line[line.index("clippond://"):].strip()
            if "Or this code: " in line:
                code = line.split("Or this code: ")[1].strip()
        return shown, link, code
