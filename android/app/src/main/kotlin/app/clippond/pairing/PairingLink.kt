package app.clippond.pairing

/** The engine checks everything else about a link. */
fun isPairingLink(text: String) = text.startsWith("clippond://pair?")
