"""What has to work on the keyboard. The first test turns it on for the others."""

import time

from keys import Keys
from tests import arrives, works_both_ways
from wait import until


def keyboard_is_set_up(phone, mac):
    keys = Keys(phone)
    phone.open()
    phone.tap("Set up")
    phone.sees("1. Turn it on")
    phone.screenshot("keyboard-setup")
    phone.shell(f"ime enable {keys.service}")
    phone.sees("Choose keyboard")
    keys.turn_on()
    phone.sees("Clippond’s keyboard is in use")
    phone.screenshot("keyboard-in-use")
    phone.shell("input keyevent HOME")


def copies_go_by_themselves(phone, mac):
    mac.phone_is("connected")
    # Nothing of ours is on the screen, which is when most things are copied.
    phone.copy("goes without a tap")
    arrives(mac, "goes without a tap")
    phone.copy("so does the next")
    arrives(mac, "so does the next")
    phone.copy("a made-up password!!", sensitive=True)
    time.sleep(3)
    assert mac.clipboard()["bytes"] == len("so does the next"), "a private copy was sent"
    with phone.picture() as (uri, size):
        phone.copy_picture(uri)
        until("the Mac has the picture", 15, lambda: mac.clipboard()["bytes"] == size)
    # What comes from the Mac must not go back to it as a new copy.
    mac.copy_text("from the Mac")
    phone.has_text("from the Mac")
    time.sleep(2)
    assert phone.clipboard()["text"] == "from the Mac"


def types_in_every_field(phone, mac):
    keys = Keys(phone)
    keys.field("text")
    keys.type("the first sentence. and the second one")
    keys.has("The first sentence. And the second one")
    phone.screenshot("keyboard-text")
    # Android 13 and 14 leave a black strip below a keyboard that doesn't draw there itself.
    assert len(set(phone.left_edge()[:200])) == 1, "the bottom of the screen has another colour"
    keys.field("email")
    keys.type("someone@example.com")
    keys.has("someone@example.com")
    keys.tap("Next")
    keys.did("action 5")
    keys.field("web")
    keys.type("example.com/page")
    keys.has("example.com/page")
    keys.tap("Go")
    keys.did("action 2")
    keys.field("message")
    keys.type("on my way ")
    keys.tap("Send")
    keys.has("On my way ")
    keys.did("action 4")
    keys.field("number")
    keys.type("12.5")
    keys.has("12.5")
    keys.field("pin")
    keys.type("4711")
    keys.has("4711")
    keys.field("phone")
    keys.type("0123*#")
    keys.has("0123*#")
    keys.field("password")
    keys.type("teh wrod")
    keys.has("teh wrod")
    phone.screenshot("keyboard-password")


def corrects_and_takes_it_back(phone, mac):
    keys = Keys(phone)
    keys.field("text")
    keys.type("teh ")
    keys.has("The ")
    keys.type("\b")
    keys.has("Teh ")
    keys.type("\b")
    keys.has("Teh")
    keys.type("  ")
    keys.has("Teh. ")
    keys.field("plain")
    keys.type("teh ")
    keys.has("teh ")


def types_on_a_web_page(phone, mac):
    keys = Keys(phone)
    keys.field("page")
    keys.type("helo there. ")
    keys.has("Hello there. ")
    keys.type("waht ")
    keys.has("Hello there. What ")
    keys.type("\b")
    keys.has("Hello there. Waht ")
    keys.type("\b\b\b\bho\n")
    keys.has("Hello there. Who\n")
    keys.draw("world")
    keys.has("Hello there. Who\nWorld")


def space_moves_the_cursor(phone, mac):
    keys = Keys(phone)
    keys.field("text")
    keys.type("one two three")
    # Held first, it goes just as far as the finger does.
    keys.slide_on_space(-4, rest=0.6)
    keys.type("x")
    keys.has("One two txhree")
    # Without a rest it moves as well, and stops at both ends.
    for steps in -9, -9:
        keys.slide_on_space(steps)
    keys.type("a")
    keys.has("AOne two txhree")
    # Holding without sliding is no space, and a tap still is one.
    keys.slide_on_space(0, rest=0.6)
    keys.type(" ")
    keys.has("A One two txhree")
    keys.field("text", start="family 👨‍👩‍👧‍👦👍🏽")
    keys.slide_on_space(-1, rest=0.6)
    keys.type(".")
    keys.has("family 👨‍👩‍👧‍👦.👍🏽")
    keys.slide_on_space(-2, rest=0.6)
    keys.type(",")
    keys.has("family ,👨‍👩‍👧‍👦.👍🏽")
    keys.field("password")
    keys.type("secret")
    keys.slide_on_space(-3, rest=0.6)
    keys.type("x")
    keys.has("secxret")
    keys.field("page")
    keys.type("one two\nthree ")
    keys.slide_on_space(-8, rest=0.6)
    keys.type("x")
    keys.has("One twxo\nThree ")


def draws_a_word(phone, mac):
    keys = Keys(phone)
    keys.field("text")
    keys.draw("hello")
    keys.has("Hello")
    keys.draw("world")
    keys.has("Hello world")


def pastes_what_was_copied(phone, mac):
    keys = Keys(phone)
    phone.copy("an earlier clip")
    phone.copy("a later clip")
    phone.copy("a made-up secret", sensitive=True)
    mac.copy_text("one from the Mac")
    phone.has_text("one from the Mac")
    keys.field("text")
    keys.tap("Paste “one from the Mac”")
    keys.has("one from the Mac")
    keys.field("text")
    keys.tap("Clipboard")
    keys.sees("an earlier clip")
    phone.screenshot("keyboard-clips")
    assert not keys.find("a made-up secret"), "a private copy is in the history"
    keys.tap("an earlier clip")
    keys.has("an earlier clip")
    keys.tap("Search clips")
    keys.type("later")
    keys.tap("a later clip")
    keys.has("an earlier clipa later clip")
    with phone.picture() as (uri, size):
        phone.copy_picture(uri)
        time.sleep(1)
        keys.field("text")
        keys.tap("Paste “Image”")
        keys.did(rf"picture image/png {size}")


def finds_an_emoji(phone, mac):
    keys = Keys(phone)
    keys.field("text")
    keys.tap("Emoji")
    keys.sees("Smileys")
    phone.screenshot("keyboard-emoji")
    keys.tap("Search emoji")
    keys.type("rocke")
    keys.tap("rocket")
    keys.has("🚀")


def fills_a_password(phone, mac):
    keys = Keys(phone)
    phone.shell("settings put secure autofill_service app.clippond.probe/.PasswordManager")
    try:
        # Android binds to the password manager only now.
        until("Android has the password manager", 10, lambda: "PasswordManager" in phone.shell("dumpsys autofill"))
        keys.field("password", fill="yes")
        keys.tap_suggested_password()
        keys.has("made-up password")
    finally:
        phone.shell("settings delete secure autofill_service")


def moves_and_edits(phone, mac):
    keys = Keys(phone)
    keys.field("text")
    keys.type("one two")
    keys.tap("Show tools")
    keys.tap("Move and edit")
    for key in "Select", "Left", "Left", "Left", "Copy", "Right", "End", "Paste":
        keys.tap(key)
    keys.has("One twotwo")
    arrives(mac, "two")
    # How much one step takes back is up to the app.
    keys.tap("Undo")
    until("it is taken back", 5, lambda: keys.text() != "One twotwo")
    keys.tap("Redo")
    keys.has("One twotwo")
    # The app would hand out dots and the last letter, which can be seen for a moment.
    keys.field("password")
    keys.type("secret")
    for key in "Move and edit", "Select all", "Copy":
        keys.tap(key)
    time.sleep(2)
    assert phone.clipboard()["text"] == "two", "a password was copied"


def switches_languages(phone, mac):
    keys = Keys(phone)
    keys.field("text")
    keys.tap("Keyboard settings")
    phone.tap("Languages")
    phone.tap("Add a language")
    phone.tap("Deutsch")
    phone.sees("Move or remove Deutsch")
    try:
        keys.field("text")
        keys.type("one two")
        # Holding space moves the cursor here too, and leaves the language alone.
        keys.slide_on_space(-3, rest=0.6)
        keys.type("x")
        keys.has("One xtwo")
        keys.sees("Space, English")
        keys.tap("Next language")
        keys.sees("Space, Deutsch")
        # Holding it offers all of them, with the first one lit.
        keys.hold("Next language")
        keys.sees("Space, English")
        # The search of a panel has no cursor, whatever the language, and gets a space.
        keys.field("text")
        keys.tap("Emoji")
        keys.tap("Search emoji")
        keys.tap("Next language")
        keys.sees("Space, Deutsch")
        keys.type("red")
        keys.slide_on_space(0, rest=0.6)
        keys.type("heart")
        keys.sees("red heart")
        # Nor does what it finds take the place of the word that was there.
        phone.copy("a made-up clip")
        keys.field("text")
        keys.type("hello")
        keys.tap("Clipboard")
        keys.tap("Search clips")
        keys.tap("Next language")
        keys.type("made")
        keys.tap("a made-up clip")
        keys.has("Helloa made-up clip")
    finally:
        # An empty one, as words take the place of the tools.
        keys.field("text")
        keys.tap("Keyboard settings")
        phone.tap("Languages")
        phone.tap("Move or remove Deutsch")
        phone.tap("Remove")
        phone.shell("input keyevent HOME")


def sending_can_be_turned_off(phone, mac):
    keys = Keys(phone)
    keys.field("text")
    before = mac.clipboard()["bytes"]
    keys.tap("Keyboard settings")
    phone.tap("Clipboard")
    phone.tap("Send copies")
    phone.screenshot("keyboard-settings-clipboard")
    phone.copy("this one stays on the phone")
    time.sleep(3)
    assert mac.clipboard()["bytes"] == before, "it was sent although sending is off"
    phone.tap("Send copies")
    phone.copy("this one goes to the Mac")
    arrives(mac, "this one goes to the Mac")
    phone.shell("input keyevent HOME")


def keyboard_survives_a_crash(phone, mac):
    keys = Keys(phone)
    keys.field("text")
    before = phone.pid()
    phone.shell(f"am crash {phone.package}")
    until("Android started it again", 30, lambda: phone.pid() not in ("", before))
    keys.field("text")
    keys.type("still here")
    keys.has("Still here")
    mac.phone_is("connected", 30)
    phone.copy("copied after a crash")
    arrives(mac, "copied after a crash")


def writes_hinglish(phone, mac):
    keys = Keys(phone)
    # It is offered on phones set to Hindi. For the app, this one is.
    phone.shell(f"cmd locale set-app-locales {phone.package} --locales hi-IN")
    try:
        # Not on the page where the last test left it.
        phone.activity("--activity-clear-task", "-n", f"{phone.package}/app.clippond.MainActivity")
        phone.sees("Add Hinglish to the keyboard?")
        phone.screenshot("keyboard-hinglish-offer")
        phone.tap("Add")
        until("the offer is gone", 10, lambda: not phone.find("Add Hinglish to the keyboard?"))
    finally:
        phone.shell(f"cmd locale set-app-locales {phone.package} --locales ''")
    keys.field("text")
    assert "space, hinglish" in keys.places(), "the space bar names another language"
    keys.type("mujhe nahu pata ")
    keys.has("Mujhe nahi pata ")
    phone.screenshot("keyboard-hinglish")
    keys.field("text")
    # Not "waht", which another test insists on, so that the keyboard has learned it.
    keys.type("theek hai thik hai, becuase ")
    keys.has("Theek hai thik hai, because ")
    # Whoever writes "nhi" is offered it first.
    for _ in range(3):
        keys.field("text")
        keys.type("abhi nhi ")
        keys.has("Abhi nhi ")
    keys.field("text")
    keys.type("abhi nh")
    # The best one is in the middle, above the g.
    places = keys.places()
    until("nhi comes first", 6, lambda: (at := keys.find("nhi")) and places["d"][0] < at[0] < places["j"][0])
    keys.tap("nhi")
    keys.has("Abhi nhi ")


def tells_nothing_on_a_locked_phone(phone, mac):
    """And types the password that unlocks a phone after a restart, when hardly anything can be read yet."""
    keys = Keys(phone)
    phone.copy("not for strangers")
    phone.shell("locksettings set-password clippond1")
    try:
        phone.shell("svc power stayon false; input keyevent SLEEP")
        time.sleep(1)
        phone.shell("svc power stayon true; input keyevent WAKEUP")
        keys.field("text", locked="yes")
        phone.screenshot("keyboard-locked")
        assert not keys.find("Paste “not for strangers”"), "it offers a clip"
        keys.tap("Clipboard")
        time.sleep(1)
        assert not keys.find("not for strangers"), "it shows the clips"
        phone.restart()
        keys.turn_on()
        phone.shell("input keyevent WAKEUP; wm dismiss-keyguard")
        until("the keys show", 20, keys.places)
        # Android 13 soon draws this screen a second time, and that hides any keyboard.
        time.sleep(5)
        until("the keys show again", 20, lambda: keys.places() or keys.tap_field())
        phone.screenshot("keyboard-before-unlock")
        keys.type("clippond1")
        keys.tap("Done")
        until("the phone is unlocked", 20, lambda: "RUNNING_UNLOCKED" in phone.shell("dumpsys user"))
    finally:
        phone.shell("locksettings clear --old clippond1")
    mac.phone_is("connected", 60)
    phone.copy("copied after the restart")
    arrives(mac, "copied after the restart")


def history_is_turned_on_where_it_is_missing(phone, mac):
    keys = Keys(phone)
    # Without any clip, the page has no filters.
    phone.copy("kept from before")
    keys.field("text")
    keys.tap("Keyboard settings")
    phone.tap("Clipboard")
    phone.tap("Keep clips")
    keys.field("text")
    keys.tap("Clipboard")
    keys.tap("Links")
    keys.sees("No links yet")
    phone.screenshot("keyboard-history-off")
    keys.tap("Turn on")
    until("the history is on", 10, lambda: not keys.find("Turn on"))
    time.sleep(1)
    # The panel is still there to show it.
    keys.sees("No links yet")
    assert not keys.find("Turn on"), "the history is still off"
    phone.screenshot("keyboard-history-on")
    phone.copy("https://example.com/kept")
    keys.field("text")
    keys.tap("Clipboard")
    keys.tap("Links")
    keys.sees("https://example.com/kept")


ALL = [
    keyboard_is_set_up,
    copies_go_by_themselves,
    types_in_every_field,
    corrects_and_takes_it_back,
    types_on_a_web_page,
    space_moves_the_cursor,
    draws_a_word,
    pastes_what_was_copied,
    finds_an_emoji,
    fills_a_password,
    moves_and_edits,
    switches_languages,
    sending_can_be_turned_off,
    keyboard_survives_a_crash,
    # Before the restart, which it has to survive as well.
    writes_hinglish,
    tells_nothing_on_a_locked_phone,
    # Last, because the history stays off if this fails halfway.
    history_is_turned_on_where_it_is_missing,
]
