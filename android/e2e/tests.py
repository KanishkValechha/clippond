"""What has to work. Each test leaves both sides connected for the next one."""

import time

from wait import until


def pair_by_link(phone, mac):
    phone.shell(f"pm grant {phone.package} android.permission.POST_NOTIFICATIONS")
    phone.open()
    phone.sees("Scan the code on your computer")
    phone.screenshot("welcome")
    shown, link, _ = mac.pairing()
    phone.activity("-a", "android.intent.action.VIEW", "-d", link, phone.package)
    phone.sees(f"10.0.2.2:{mac.port}")
    phone.screenshot("link")
    time.sleep(1)
    phone.tap("Pair")
    phone.sees("Paired with Test Mac")
    assert shown.wait(10) == 0
    mac.phone_is("connected")
    phone.sees("Copy something on Test Mac.")
    phone.screenshot("paired")
    mac.copy_text("the first clip")
    phone.has_text("the first clip")
    phone.sees("It works. A clip came from Test Mac.")
    phone.screenshot("it-works")
    phone.tap("Done")
    phone.sees("Connected to Test Mac")
    phone.shell("input keyevent HOME")


def text_to_phone(phone, mac):
    for text in "plain", "https://example.com/a?b=c&d=e", "नमस्ते 👋🏽\nzwei\tZeilen":
        mac.copy_text(text)
        phone.has_text(text)
    mac.copy_noise(300_000, png=False)
    until("the phone has a long text", 10, lambda: len(phone.clipboard().get("text", "")) == 300_000)
    assert phone.clipboard()["id"], "the clip is not marked as ours"


def image_to_phone(phone, mac):
    size = mac.copy_noise(3_000_000, png=True)["bytes"]
    until("the phone has the image", 15, lambda: phone.clipboard().get("image") == size)


def send_with_tile(phone, mac):
    tile = f"{phone.package}/app.clippond.send.SendTile"
    phone.shell(f"cmd statusbar add-tile {tile}")
    phone.copy("sent with the tile")
    time.sleep(1)
    phone.shell(f"cmd statusbar click-tile {tile}")
    arrives(mac, "sent with the tile")
    phone.copy("a made-up password", sensitive=True)
    phone.shell(f"cmd statusbar click-tile {tile}")
    time.sleep(3)
    assert mac.clipboard()["bytes"] == len("sent with the tile"), "a private clip was sent"
    with phone.picture() as (uri, size):
        phone.copy_picture(uri)
        phone.shell(f"cmd statusbar click-tile {tile}")
        until("the Mac has the picture", 15, lambda: mac.clipboard()["bytes"] == size)
    phone.shell(f"cmd statusbar remove-tile {tile}; cmd statusbar collapse")


def share_text(phone, mac):
    share = f"{phone.package}/app.clippond.send.ShareActivity"
    phone.copy("not to be touched")
    phone.activity("-n", share, "-a", "android.intent.action.SEND", "-t", "text/plain",
                   "--es", "android.intent.extra.TEXT", "shared text")
    arrives(mac, "shared text")
    phone.activity("-n", share, "-a", "android.intent.action.PROCESS_TEXT", "-t", "text/plain",
                   "--es", "android.intent.extra.PROCESS_TEXT", "selected text!")
    arrives(mac, "selected text!")
    assert phone.clipboard()["text"] == "not to be touched"


def share_image(phone, mac):
    with phone.picture() as (uri, size):
        phone.activity("-n", f"{phone.package}/app.clippond.send.ShareActivity", "-a", "android.intent.action.SEND",
                       "-d", uri, "-t", "image/png", "--grant-read-uri-permission",
                       "--eu", "android.intent.extra.STREAM", uri)
        until("the Mac has the picture", 15, lambda: mac.clipboard()["bytes"] == size)


def killed_app_comes_back(phone, mac):
    before = phone.pid()
    phone.shell(f"am crash {phone.package}")
    until("Android started it again", 60, lambda: phone.pid() not in ("", before))
    mac.phone_is("connected", 30)
    phone.shell("am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS", check=False)
    works_both_ways(phone, mac, "after a crash")
    phone.shell(f"am force-stop {phone.package}")
    until("the phone is gone", 40, lambda: mac.phone()["state"] != "connected")
    phone.open()
    mac.phone_is("connected")
    phone.shell("input keyevent HOME")
    works_both_ways(phone, mac, "after a forced stop")


def lost_computer_is_told(phone, mac):
    assert phone.notification() == "Connected to Test Mac", phone.notification()
    mac.kill()
    until("the phone no longer says connected", 20,
          lambda: phone.notification() == "Test Mac is not connected")
    mac.start()
    mac.phone_is("connected", 40)
    until("the phone says connected", 5, lambda: phone.notification() == "Connected to Test Mac")
    works_both_ways(phone, mac, "after a restart of the Mac")


def network_goes_and_comes(phone, mac):
    phone.shell("cmd connectivity airplane-mode enable")
    until("the phone says so", 20, lambda: phone.notification() == "Test Mac is not connected")
    until("the Mac says so", 40, lambda: mac.phone()["state"] != "connected")
    mac.copy_text("copied while offline")
    phone.shell("cmd connectivity airplane-mode disable")
    mac.phone_is("connected", 40)
    phone.has_text("copied while offline")
    phone.shell("svc wifi disable")
    time.sleep(2)
    mac.phone_is("connected", 40)
    works_both_ways(phone, mac, "without Wi-Fi")
    phone.shell("svc wifi enable")
    time.sleep(5)
    mac.phone_is("connected", 40)
    works_both_ways(phone, mac, "with Wi-Fi")


def sleeps_with_the_screen(phone, mac):
    phone.shell("svc power stayon false; input keyevent SLEEP")
    mac.phone_is("asleep", 15)
    mac.copy_text("copied while it slept")
    phone.shell("dumpsys deviceidle force-idle")
    time.sleep(5)
    assert mac.phone()["state"] == "asleep"
    phone.shell("dumpsys deviceidle unforce; svc power stayon true; input keyevent WAKEUP; wm dismiss-keyguard")
    mac.phone_is("connected", 10)
    phone.has_text("copied while it slept", 5)


def sleeps_for_long(phone, mac):
    """A clip over five minutes old is not sent by itself, except to a phone that slept."""
    phone.shell("svc power stayon false; input keyevent SLEEP")
    mac.phone_is("asleep", 15)
    mac.copy_text("copied long before it woke")
    time.sleep(310)
    phone.shell("svc power stayon true; input keyevent WAKEUP; wm dismiss-keyguard")
    phone.has_text("copied long before it woke", 10)


def says_so_without_notifications(phone, mac):
    """Android then shows a toast only for the app in front."""
    phone.shell(f"pm revoke {phone.package} android.permission.POST_NOTIFICATIONS")
    phone.open()
    mac.phone_is("connected")
    phone.shell("input keyevent HOME")
    tile = f"{phone.package}/app.clippond.send.SendTile"
    phone.shell(f"cmd statusbar add-tile {tile}")
    phone.copy("sent without notifications")
    phone.shell(f"cmd statusbar click-tile {tile}")
    until("a toast shows", 8, lambda: " Toast}" in phone.shell("dumpsys window windows"))
    arrives(mac, "sent without notifications")
    until("the activity is gone", 5, lambda: "SendClipboardActivity" not in phone.shell("dumpsys activity activities"))
    phone.shell(f"cmd statusbar remove-tile {tile}; cmd statusbar collapse")
    phone.shell(f"pm grant {phone.package} android.permission.POST_NOTIFICATIONS")


def pause(phone, mac):
    phone.open()
    phone.sees("Connected to Test Mac")
    phone.screenshot("home")
    phone.tap("Sync")
    phone.sees("Paused. Nothing is sent or received.")
    phone.screenshot("paused")
    phone.copy("mine")
    mac.copy_text("while paused")
    time.sleep(3)
    assert phone.clipboard()["text"] == "mine"
    phone.tap("Sync")
    phone.sees("Connected to Test Mac")
    phone.shell("input keyevent HOME")
    works_both_ways(phone, mac, "after a pause")


def asks_nobody_about_updates(phone, mac):
    """A debug build has nothing about updates. In a release build they were switched off before the first test."""
    phone.open()
    phone.tap("Settings")
    phone.sees("Port")
    phone.screenshot("settings")
    if phone.package != "app.clippond":
        assert not phone.find("Look for new versions") and not phone.find("Check now")
    assert not phone.jobs(), "something is planned"
    phone.shell("input keyevent BACK; input keyevent HOME")


def removed_by_the_computer(phone, mac):
    mac.ask({"do": {"cmd": "remove_device", "device": mac.phone()["id"]}})
    until("the notification is gone", 15, lambda: phone.notification() is None)
    phone.open()
    phone.sees("Scan the code on your computer")
    phone.screenshot("removed")
    tile = f"{phone.package}/app.clippond.send.SendTile"
    phone.shell(f"cmd statusbar add-tile {tile}")
    phone.copy("for nobody")
    phone.shell(f"cmd statusbar click-tile {tile}")
    time.sleep(3)
    assert phone.notification() is None, "a notification without a service"
    phone.shell(f"cmd statusbar remove-tile {tile}; cmd statusbar collapse")


def pair_by_code(phone, mac):
    shown, _, code = mac.pairing()
    phone.open()
    phone.tap("Enter a link or code")
    phone.tap("Address of the computer")
    phone.shell(f"input text 10.0.2.2:{mac.port}")
    phone.tap("Six-digit code")
    phone.shell(f"input text {code.replace(' ', '')}")
    phone.screenshot("enter-code")
    phone.shell("input keyevent ENTER")
    phone.tap("Done")
    assert shown.wait(10) == 0
    mac.phone_is("connected")
    phone.shell("input keyevent HOME")
    works_both_ways(phone, mac, "after pairing again")


def restarted_phone_comes_back(phone, mac):
    phone.restart()
    mac.phone_is("connected", 90)
    phone.shell("input keyevent WAKEUP; wm dismiss-keyguard")
    works_both_ways(phone, mac, "after a restart of the phone")


ALL = [
    pair_by_link,
    text_to_phone,
    image_to_phone,
    send_with_tile,
    share_text,
    share_image,
    killed_app_comes_back,
    lost_computer_is_told,
    network_goes_and_comes,
    sleeps_with_the_screen,
    says_so_without_notifications,
    pause,
    asks_nobody_about_updates,
    removed_by_the_computer,
    pair_by_code,
    restarted_phone_comes_back,
]

# Only by name, as they take minutes.
SLOW = [sleeps_for_long]


def arrives(mac, text):
    """The daemon tells only how large a clip is, so give each its own length."""
    until("the Mac has it", 10, lambda: mac.clipboard()["bytes"] == len(text.encode()))


def works_both_ways(phone, mac, when):
    mac.copy_text(f"from the Mac {when}")
    phone.has_text(f"from the Mac {when}")
    text = f"from the phone {when}, which is longer"
    phone.activity("-n", f"{phone.package}/app.clippond.send.ShareActivity", "-a", "android.intent.action.SEND",
                   "-t", "text/plain", "--es", "android.intent.extra.TEXT", text)
    arrives(mac, text)
