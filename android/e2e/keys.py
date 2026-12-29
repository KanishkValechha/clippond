"""Types on Clippond's keyboard the way a finger does, in a field of the probe app."""

import re
import shlex
import xml.etree.ElementTree as ElementTree

from phone import ISOLATES
from wait import until

# What the keyboard calls the keys that aren't letters.
SPOKEN = {
    ".": "Full stop", ",": "Comma", "'": "Apostrophe", "?": "Question mark", "!": "Exclamation mark",
    "-": "Minus", "/": "Slash", "\n": "Enter", "\b": "Delete",
}


class Keys:
    def __init__(self, phone):
        self.phone = phone
        # Android's own way to write it leaves out the package if both are the same.
        name = "app.clippond" if phone.package != "app.clippond" else ""
        self.service = f"{phone.package}/{name}.keyboard.KeyboardService"

    def turn_on(self):
        # The emulator has a hardware keyboard, and Android then hides the one on the screen.
        self.phone.shell("settings put secure show_ime_with_hard_keyboard 1; "
                         f"ime enable {self.service}; ime set {self.service}")

    def field(self, kind, **extras):
        """Opens a new, empty field, and waits for the keys."""
        given = "".join(f" -e {name} {shlex.quote(value)}" for name, value in extras.items())
        self.phone.shell("am force-stop app.clippond.probe; "
                         f"am start -W -n app.clippond.probe/.FieldActivity -e kind {kind}{given}")
        until("the keys show", 15, self.places)

    def nodes(self):
        """Everything in all windows, as the keyboard has one of its own."""
        dump = self.phone.adb("exec-out", "uiautomator dump --windows /dev/tty", check=False)
        end = dump.rfind("</displays>")
        if end < 0:
            return []
        return list(ElementTree.fromstring(dump[dump.index("<?xml"):end] + "</displays>").iter("node"))

    def places(self):
        """The middle of every key, by its name in small letters."""
        return {node.get("content-desc").lower(): middle(node) for node in self.nodes()
                if node.get("class") == "android.inputmethodservice.Keyboard$Key"}

    def type(self, text):
        """Only what is on the page that shows. Capitals are left to the keyboard."""
        places = self.places()
        space = next((place for name, place in places.items() if name.startswith("space")), None)
        taps = (space if c == " " else places[SPOKEN.get(c, c).lower()] for c in text)
        self.phone.shell("; ".join(f"input tap {x} {y}" for x, y in taps))

    def draw(self, word):
        """Slides over the letters without letting go."""
        places = self.places()
        points = [places[c] for c in word]
        moves = [f"input motionevent DOWN {points[0][0]} {points[0][1]}"]
        for (x, y), (to_x, to_y) in zip(points, points[1:]):
            moves += [f"input motionevent MOVE {x + (to_x - x) * i // 3} {y + (to_y - y) * i // 3}" for i in (1, 2, 3)]
        self.phone.shell("; ".join([*moves, f"input motionevent UP {points[-1][0]} {points[-1][1]}"]))

    def slide_on_space(self, steps, rest=0.0):
        """So many characters to the right, or to the left if negative, after resting there for so many seconds."""
        places = self.places()
        x, y = next(place for name, place in places.items() if name.startswith("space"))
        # A step is 0.3 of a letter key. Half of one more, so as not to end right where the next begins.
        step = (places["w"][0] - places["q"][0]) * 0.3
        way = round(step * (abs(steps) + 0.5) * (1 if steps > 0 else -1)) if steps else 0
        moves = [f"input motionevent MOVE {x + way * i // 4} {y}" for i in (1, 2, 3, 4)] if steps else []
        self.phone.shell("; ".join([f"input motionevent DOWN {x} {y}", f"sleep {rest}", *moves,
                                    f"input motionevent UP {x + way} {y}"]))

    def find(self, name):
        """Where the thing with this name or text is, the keyboard's before Android's own."""
        named = [node for node in self.nodes()
                 if name in (node.get("text").translate(ISOLATES), node.get("content-desc").translate(ISOLATES))]
        named.sort(key=lambda node: node.get("package") == "com.android.systemui")
        return middle(named[0]) if named else None

    def sees(self, name, limit=10):
        return until(f"“{name}” shows", limit, lambda: self.find(name))

    def tap(self, name):
        x, y = self.sees(name)
        self.phone.shell(f"input tap {x} {y}")

    def hold(self, name, ms=700):
        x, y = self.sees(name)
        self.phone.shell(f"input swipe {x} {y} {x} {y} {ms}")

    def tap_field(self):
        for node in self.nodes():
            if node.get("class") == "android.widget.EditText":
                self.phone.shell("input tap {} {}".format(*middle(node)))

    def tap_suggested_password(self):
        """The password manager draws it, and Android doesn't say what it reads."""
        def find():
            # Only suggestions, and more tools than fit, are in a row that can be scrolled.
            rows = [node for node in self.nodes() if node.get("package") == self.phone.package
                    and node.get("class") == "android.widget.HorizontalScrollView"]
            return [middle(list(row.iter("node"))[-1]) for row in rows]
        x, y = until("a suggestion of the password manager", 15, find)[0]
        self.phone.shell(f"input tap {x} {y}")

    def _said(self, name):
        return next((n.get("text") for n in self.nodes() if n.get("resource-id") == f"app.clippond.probe:id/{name}"), "")

    def text(self):
        return self._said("has")

    def has(self, text, limit=6):
        """The field has just this in it."""
        try:
            until("the field has it", limit, lambda: self.text() == text)
        except AssertionError:
            raise AssertionError(f"the field has {self.text()!r}, not {text!r}") from None

    def did(self, what, limit=10):
        until(f"the app was told “{what}”", limit, lambda: re.fullmatch(what, self._said("did")))


def middle(node):
    left, top, right, bottom = map(int, re.findall(r"-?\d+", node.get("bounds")))
    return (left + right) // 2, (top + bottom) // 2
