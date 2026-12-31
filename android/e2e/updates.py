"""What has to work when a new version comes. `run.py update` runs all of it, with builds of its own.

Each test starts with the old version, whatever the one before it has left.
"""

import re
import signal
import threading
import time
from contextlib import contextmanager

from keyboard import keyboard_is_set_up
from keys import Keys
from phone import ISOLATES
from releases import NEW, Releases
from tests import works_both_ways
from wait import until

OFFER = f"Clippond {NEW} is out. A test."
NOT_SIGNED = "What came isn’t what Clippond’s makers signed, so it wasn’t used."
NO_ANSWER = "GitHub has no good answer right now. Try again later."
WAITS = "The update is ready. It waits until no clip is on its way."
NOT_ALLOWED = "This phone didn’t let Clippond install it. On a Samsung phone, Auto Blocker may be why."
INSTALLS = "Android installs the update. Clippond closes for it."
# As in UpdateJobs.
LOOK, FETCH, INSTALL = 1, 2, 3

github = Releases()

# Android asks about an update if another app has claimed them. That works only for the first installation.
INSTALLED_BY_ANOTHER = ["-i", "app.clippond.probe", "--update-ownership"]


def it_has_looked_by_itself(phone, mac):
    """Once since it was installed, and nobody was asked about it."""
    until("it looks", 60, lambda: github.requests)
    (path, headers), = github.requests
    assert path == "/latest/download/update.json", path
    assert headers.pop("User-Agent") == "Clippond"
    assert set(headers) <= {"Host", "Connection", "Accept-Encoding"}, headers
    github.offer(phone.version())
    open_settings(phone)
    assert is_on(phone, "Look for new versions")
    assert is_on(phone, "Install by itself")
    phone.sees("Android doesn’t let Clippond install apps yet.")
    phone.tap("Check now")
    phone.sees("This is the newest version.")
    phone.screenshots_of("update-newest")


def android_asks_the_user(phone, mac):
    """First for the permission. Then about the update, but only as long as another app is responsible for it."""
    start_with_the_old(phone)
    old = phone.version()
    offered(phone)
    phone.sees(f"{OFFER} Android asks first whether Clippond may install apps. "
               "After that, new versions install by themselves.")
    phone.screenshots_of("update-offer")
    phone.tap("Update")
    phone.sees("Allow from this source")
    phone.screenshots_of("update-permission")
    phone.tap("Allow from this source")
    phone.shell("input keyevent BACK")
    phone.sees("Cancel", 30)
    phone.screenshots_of("update-android-asks")
    phone.tap("Cancel")
    phone.sees(OFFER)
    assert phone.version() == old

    # Nobody could answer at another time. With the permission it is to install by itself.
    until("it wants to install it", 20, lambda: INSTALL in phone.jobs())
    phone.shell(f"run-as {phone.package} rm -f shared_prefs/updates.xml")
    with screen_off(phone):
        run_job(phone, INSTALL)
        until("it tells the user instead", 20, lambda: phone.notification("updates") == f"Clippond {NEW} is out.")
        assert phone.version() == old
    let_it_install_by_itself(phone, False)
    open_home(phone)

    phone.tap("Update")
    phone.sees("Update anyway", 30)
    with turned(phone):
        phone.sees("Update anyway")
        # Longer than it takes to take the question back.
        time.sleep(15)
        phone.sees("Update anyway")
    # Whoever comes back without an answer gets the offer again.
    phone.open()
    phone.sees(INSTALLS)
    phone.sees(OFFER, 20)
    assert phone.version() == old

    phone.tap("Update")
    phone.tap("Update anyway", 30)
    is_new(phone, mac)


def what_looks_wrong_is_not_offered(phone, mac):
    start_with_the_old(phone)
    open_settings(phone)
    for wrong, words in (
        (dict(version="99.9.9", key="theirs.key"), NOT_SIGNED),
        (None, NO_ANSWER),
        # GitHub answers, and leads to nobody.
        ("http://127.0.0.1:1/", NO_ANSWER),
        # Older than what it has seen.
        (dict(version="0.0.9"), NO_ANSWER),
    ):
        github.files = {}
        github.leads_to = wrong if isinstance(wrong, str) else None
        if isinstance(wrong, dict):
            github.offer(**wrong)
        phone.tap("Check now")
        phone.sees(words)
    github.disconnect(phone)
    phone.tap("Check now")
    phone.sees("GitHub can’t be reached.")
    phone.screenshots_of("update-offline")
    github.connect(phone)
    phone.shell("input keyevent BACK")
    phone.sees("Connected to Test Mac")
    assert not re.search("99.9.9|0.0.9", str(phone.texts())), "it offers what it refused"


def an_offer_can_wait_for_the_user(phone, mac):
    """Looked for in the background. Nothing more is fetched, and one notification says so."""
    start_with_the_old(phone)
    github.offer()
    # That it was told before, as another test may have had the same offer.
    phone.shell(f"run-as {phone.package} rm -f shared_prefs/updates.xml")
    a_day_passes(phone)
    # Without the permission nothing can be shown. It is told later, and not taken for said.
    phone.shell(f"pm revoke {phone.package} android.permission.POST_NOTIFICATIONS")
    phone.open()
    leave(phone)
    run_job(phone, LOOK)
    until("it has looked", 10, lambda: github.asked_for("update.json"))
    time.sleep(2)
    assert phone.notification("updates") is None
    phone.shell(f"pm grant {phone.package} android.permission.POST_NOTIFICATIONS")
    a_day_passes(phone)
    phone.open()
    leave(phone)
    run_job(phone, LOOK)
    until("the phone says so", 10, lambda: phone.notification("updates") == f"Clippond {NEW} is out.")
    show_notifications(phone, "update-offered-notification", f"Clippond {NEW} is out.")
    assert not github.asked_for(".apk"), "it was fetched although nobody wants that yet"
    phone.open()
    phone.sees("Skip")
    until("the notification is gone", 5, lambda: phone.notification("updates") is None)


def github_is_asked_once_a_day(phone, mac):
    """Also if the app ends in the middle of it, for which Android starts the job again."""
    start_with_the_old(phone)
    github.offer()
    a_day_passes(phone)
    github.requests.clear()
    github.manner, github.manner_for = "slow", ".json"
    try:
        run_job(phone, LOOK)
        until("it looks", 10, lambda: github.asked_for("update.json"))
        crash(phone)
        github.go_on.set()
        run_job(phone, LOOK)
        time.sleep(5)
        assert len(github.asked_for("update.json")) == 1, github.asked_for("update.json")
    finally:
        github.manner, github.manner_for = "whole", ".apk"


def a_failed_update_changes_nothing(phone, mac):
    start_with_the_old(phone)
    old = phone.version()
    offered(phone)
    github.manner = "half"
    phone.tap("Update")
    phone.sees("The connection broke off.")
    github.manner = "error"
    phone.tap("Try again")
    phone.sees(NO_ANSWER)
    github.disconnect(phone)
    phone.tap("Try again")
    phone.sees("GitHub can’t be reached.")
    github.connect(phone)
    github.manner = "whole"
    with no_room(phone):
        phone.tap("Try again")
        phone.sees("The update couldn’t be saved. The phone may be full.")
    github.offer(changed=True)
    phone.tap("Try again")
    phone.sees(NOT_SIGNED)
    phone.screenshots_of("update-failed")
    assert not phone.find("Download"), "it sends people to what it has just refused"
    # The right signature on the wrong APK.
    github.offer(apk="theirs.apk")
    look(phone)
    phone.tap("Update")
    phone.sees("Android can’t install the new version on this phone.", 30)
    github.offer()
    look(phone)
    with nobody_may_install(phone):
        phone.tap("Update")
        phone.sees(NOT_ALLOWED, 30)
    assert phone.version() == old
    phone.shell("input keyevent HOME")
    works_both_ways(phone, mac, "after failed updates")


def a_killed_app_starts_over(phone, mac):
    start_with_the_old(phone)
    old = phone.version()
    offered(phone)
    github.manner = "slow"
    phone.tap("Update")
    phone.sees("Getting the update, 50%", 20)
    phone.screenshots_of("update-fetching")
    crash(phone)
    github.go_on.set()
    offered(phone)
    phone.tap("Update")
    until("it is fetched again", 20, lambda: len(github.asked_for(".apk")) == 2)
    kill_while_installing(phone)
    time.sleep(5)
    # Either is whole, as Android changes them in one step.
    print("    left with", phone.version(), flush=True)
    assert phone.version() in (old, NEW)
    mac.phone_is("connected", 30)
    phone.shell("input keyevent HOME")
    works_both_ways(phone, mac, "after a crash while installing")


def a_tap_brings_the_new_version(phone, mac):
    start_with_the_old(phone)
    # Now, as only the last few clips are in sight.
    phone.copy("kept from before the update")
    keeps = what_it_has(phone, mac)
    offered(phone)
    phone.tap("Update")
    is_new(phone, mac)
    show_notifications(phone, "update-done-notification", f"Clippond was updated to {NEW}.")
    assert what_it_has(phone, mac) == keeps
    phone.open()
    phone.sees(f"Clippond was updated to {NEW}.")
    phone.screenshots_of("update-done")
    phone.tap("Dismiss")
    assert phone.notification("updates") is None


def a_clip_on_its_way_comes_first(phone, mac):
    start_with_the_old(phone)
    old = phone.version()
    offered(phone)
    with a_clip_on_its_way(phone, mac):
        phone.tap("Update")
        phone.sees(WAITS)
        # Nothing of Android is open yet that could be taken back.
        leave(phone)
        phone.open()
        time.sleep(12)
        phone.sees(WAITS)
        phone.screenshots_of("update-waiting")
        assert phone.version() == old, "it broke off a clip"
    is_new(phone, mac)


def installs_by_itself(phone, mac):
    start_with_the_old(phone)
    old = phone.version()
    github.offer()
    wifi_is_metered(phone, True)
    let_it_install_by_itself(phone, True)
    phone.screenshots_of("update-settings")
    phone.tap("Check now")
    phone.sees("There is a new version.")
    phone.shell("input keyevent HOME")
    time.sleep(3)
    assert not github.asked_for(".apk"), "it was fetched on a network that costs money"
    github.manner = "error"
    wifi_is_metered(phone, False)
    until("it tries to fetch it", 30, lambda: github.asked_for(".apk"))
    # A server in trouble is no reason to give up. If the app is started for this job, it goes through at once.
    github.manner = "slow"
    run_job(phone, FETCH)
    until("it fetches", 30, lambda: len(github.asked_for(".apk")) == 2)
    crash(phone)
    github.go_on.set()
    run_job(phone, FETCH)
    until("it is there", 60, lambda: INSTALL in phone.jobs())
    assert len(github.asked_for(".apk")) == 3, "a download was broken off to begin anew"
    # Whoever wants no more looking doesn't want what was found before either.
    open_settings(phone)
    phone.tap("Look for new versions")
    until("nothing is planned any more", 5, lambda: not phone.jobs())
    phone.tap("Look for new versions")
    until("it is planned again", 10, lambda: INSTALL in phone.jobs())

    keys = Keys(phone)
    keys.field("text")
    keys.type("somebody ")
    run_job(phone, INSTALL)
    keys.type("types")
    time.sleep(5)
    keys.has("Somebody types")
    assert phone.version() == old, "it was installed under somebody's hands"

    # Now, as only the last few clips are in sight.
    phone.copy("kept from before the update")
    keeps = what_it_has(phone, mac)
    with a_clip_on_its_way(phone, mac):
        with screen_off(phone):
            run_job(phone, INSTALL)
            time.sleep(3)
        assert phone.version() == old, "it broke off a clip"
    with screen_off(phone):
        run_job(phone, INSTALL)
        until("the new version is there", 60, lambda: phone.version() == NEW)
    is_new(phone, mac)
    assert what_it_has(phone, mac) == keeps
    open_settings(phone)
    assert is_on(phone, "Install by itself")


ALL = [
    it_has_looked_by_itself,
    android_asks_the_user,
    what_looks_wrong_is_not_offered,
    an_offer_can_wait_for_the_user,
    github_is_asked_once_a_day,
    a_failed_update_changes_nothing,
    a_killed_app_starts_over,
    a_tap_brings_the_new_version,
    a_clip_on_its_way_comes_first,
    installs_by_itself,
]


def phone_has_something_to_lose(phone, mac):
    """What an update must not take away. The others need it."""
    keyboard_is_set_up(phone, mac)
    keys = Keys(phone)
    keys.field("text")
    # A word is known from the second time on, and the first of these gets a capital.
    keys.type("zorblat zorblat zorblat ")
    open_settings(phone)
    before = mac.phone()["name"]
    phone.tap("Name of this phone")
    phone.shell("input keyevent MOVE_END; input text ' of old'")
    phone.tap("Save")
    until("the Mac knows another name", 10, lambda: mac.phone()["name"] != before)
    phone.shell("input keyevent HOME")


def what_it_has(phone, mac):
    keys = Keys(phone)
    keys.field("text")
    keys.type("zorb")
    keys.sees("Zorblat")
    keys.field("text")
    keys.tap("Clipboard")
    keys.sees("kept from before the update")
    phone.shell("input keyevent HOME")
    return mac.phone()["id"], mac.phone()["name"], phone.shell("settings get secure default_input_method")


def is_new(phone, mac):
    """And nobody has opened it."""
    until("the new version is there", 60, lambda: phone.version() == NEW)
    until("it says so", 20, lambda: phone.notification("updates") == f"Clippond was updated to {NEW}.")
    until("the service runs", 20, lambda: phone.notification() == "Connected to Test Mac")
    mac.phone_is("connected")
    works_both_ways(phone, mac, "after an update")
    # A field that is opened within three seconds gets no keyboard before it is opened again. Android is like that
    # with every keyboard that was just replaced. Going back to a field or waking the phone is enough.
    time.sleep(4)


def start_with_the_old(phone):
    """With all that it had. Android lets a debug build go back."""
    phone.shell("cmd statusbar collapse")
    if phone.version() == NEW:
        phone.adb("install", "-r", "-d", str(phone.apk), limit=120)
    phone.shell(f"run-as {phone.package} rm -f cache/update.apk")
    open_home(phone)
    phone.sees("Connected to Test Mac", 30)
    github.connect(phone)
    github.requests.clear()
    github.go_on.clear()


def offered(phone):
    github.offer()
    look(phone)
    phone.sees("Update")


def look(phone):
    open_settings(phone)
    phone.tap("Check now")
    phone.sees("There is a new version.")
    open_home(phone)


def open_home(phone):
    """It opens on the page that was left."""
    phone.open()
    while phone.find("Back"):
        phone.shell("input keyevent BACK")


def leave(phone):
    phone.shell("input keyevent HOME")
    until("its screen is gone", 10, lambda: re.search(
        rf"{re.escape(phone.package)}/app.clippond.MainActivity.*\n(?:.*\n){{0,40}}?.*state=STOPPED",
        phone.shell("dumpsys activity activities")))


def open_settings(phone):
    open_home(phone)
    phone.tap("Settings")
    phone.sees("Name of this phone")


def nobody_looks(phone):
    """A release build would ask GitHub a minute after its first start. A debug build asks nobody."""
    if phone.package != "app.clippond":
        return
    open_settings(phone)
    if is_on(phone, "Look for new versions"):
        phone.tap("Look for new versions")
    until("nothing is planned", 5, lambda: not phone.jobs())
    assert not is_on(phone, "Look for new versions")
    open_home(phone)
    phone.shell("input keyevent HOME")


def let_it_install_by_itself(phone, yes):
    open_settings(phone)
    if is_on(phone, "Install by itself") != yes:
        phone.tap("Install by itself")
    assert is_on(phone, "Install by itself") == yes


def is_on(phone, switch):
    left, top, right, bottom = phone.sees(switch)
    for node in phone.nodes():
        around = tuple(map(int, re.findall(r"\d+", node.get("bounds"))))
        if node.get("checkable") == "true" and around[1] <= top and bottom <= around[3]:
            return node.get("checked") == "true"
    raise AssertionError(f"“{switch}” is no switch")


def run_job(phone, job):
    phone.shell(f"cmd jobscheduler run -f {phone.package} {job}")


def kill_while_installing(phone):
    """All of it on the phone, as copying the file to Android takes only a moment."""
    active = "dumpsys package installs | sed '/^Finalized/q'"
    phone.shell(f"until {active} | grep -q {phone.package}; do :; done; "
                f"run-as {phone.package} kill -9 $(pidof {phone.package})")


def a_day_passes(phone):
    """The app reads the file when it starts, which it does by itself."""
    before = phone.pid()
    phone.shell(f"""run-as {phone.package} sed -i 's/"next_ms": *[0-9]*/"next_ms": 1/' no_backup/updates.json; """
                f"run-as {phone.package} kill -9 {before}")
    until("Android started it again", 60, lambda: phone.pid() not in ("", before))


def crash(phone):
    before = phone.pid()
    phone.shell(f"am crash {phone.package}")
    until("Android started it again", 60, lambda: phone.pid() not in ("", before))
    phone.shell("am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS", check=False)


def wifi_is_metered(phone, yes):
    # It says that it failed even if it didn't.
    phone.shell(f"cmd netpolicy set metered-network AndroidWifi {str(yes).lower()}", check=False)
    assert f"AndroidWifi;{str(yes).lower()}" in phone.shell("cmd netpolicy list wifi-networks")


def show_notifications(phone, name, title):
    if phone.screenshots:
        phone.shell("cmd statusbar expand-notifications")
        # Android puts more words into the same line.
        until("it is in sight", 10, lambda: any(title in n.get("text").translate(ISOLATES) for n in phone.nodes()))
        phone.screenshots_of(name)
        phone.shell("cmd statusbar collapse")


@contextmanager
def screen_off(phone):
    phone.shell("svc power stayon false; input keyevent SLEEP")
    try:
        yield
    finally:
        phone.shell("svc power stayon true; input keyevent WAKEUP; wm dismiss-keyguard")


@contextmanager
def turned(phone):
    phone.shell("settings put system accelerometer_rotation 0; settings put system user_rotation 1")
    try:
        yield
    finally:
        phone.shell("settings put system user_rotation 0")


@contextmanager
def nobody_may_install(phone):
    """Only root may say so, which the emulator lets us be."""
    phone.shell("su 0 pm set-user-restriction no_install_apps 1")
    try:
        yield
    finally:
        # Android saves it a little later, and the emulator is switched off without warning.
        phone.shell("su 0 pm set-user-restriction no_install_apps 0; sleep 4; su 0 sync")


@contextmanager
def no_room(phone):
    """A cache folder that takes nothing. Filling the emulator would fill this computer."""
    phone.shell(f"run-as {phone.package} chmod 500 cache")
    try:
        yield
    finally:
        phone.shell(f"run-as {phone.package} chmod 771 cache")


@contextmanager
def a_clip_on_its_way(phone, mac):
    """For half a minute at least, because the Mac hardly gets to do anything. It answers just often enough."""
    size = mac.copy_noise(50_000_000, png=True)["bytes"]
    until("some of it was sent", 10, lambda: "'sending'" in str(mac.view()["last"]))
    done = threading.Event()

    def slow_down():
        while not done.wait(0.02):
            mac.process.send_signal(signal.SIGSTOP)
            # However short it runs, it fills the buffers. So how long it stands still is what counts.
            done.wait(1)
            mac.process.send_signal(signal.SIGCONT)

    slow = threading.Thread(target=slow_down)
    slow.start()
    try:
        yield
        assert phone.clipboard().get("image") != size, "it was there already, so this has shown nothing"
    finally:
        done.set()
        slow.join()
    until("the phone has the picture after all", 30, lambda: phone.clipboard().get("image") == size)
