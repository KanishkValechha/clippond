# Checks on the Samsung phone

What an emulator can't tell us. Part 1 takes about twenty minutes, and part 2 runs by itself over a night. Use made-up text. Note the model, the Android version and the One UI version first (Settings, About phone, Software information).

Stop at the first check that fails and say which one it was. Everything after it may fail for the same reason.

## 1. Copying both ways

| Do this | It works if |
|---|---|
| Copy a word on the Mac, then paste on the phone | It is the word |
| Copy a picture on the Mac, then paste it in a message | It is the picture |
| Copy a word on the phone, pull down Quick Settings, tap "Send clipboard", then paste on the Mac | A message says "Sent to" and the Mac's name, and the Mac has the word |
| Select text in the browser, open the menu with the three dots, choose "Send to computer" | The Mac has the text |
| Share a photo from Gallery to Clippond | The Mac has the photo |
| Lock the phone, copy a word on the Mac, wait ten minutes, unlock, paste | It is the word |
| Turn off Wi-Fi with Tailscale on, then copy both ways | Both arrive, and the app says "VPN" |
| Quit Clippond on the Mac | Within ten seconds the notification no longer says "Connected" |

## 2. Overnight

Leave the phone off the charger and locked. In the morning:

1. Copy a word on the Mac while the phone is still locked, then unlock it and paste. It should be the word, though you opened nothing.
2. Copy a word on the phone and tap "Send clipboard". It should reach the Mac.
3. Look at Settings, Battery, and note what Clippond used. Under 1% is the aim.
