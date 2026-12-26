//! What `--help` says, in general and about each command.

pub const HELP: &str = "\
Copy on one device, paste on another.

Usage: clippond [--profile <folder>] <command>

Commands:
  daemon            Run Clippond without a window
  status            Show whether everything is connected
  pair              Show a link and a code, and wait for another device
  join [<target>]   Pair with a device that is showing a link or a code
  devices           List the paired devices
  remove <device>   Stop trusting a device, by name or ID
  fetch <device>    Get its last clip, if that was too old to come by itself
  pause             Stop sending and receiving
  resume            Start again
  watch             Show what happens as it happens
  stop              Quit Clippond

Options:
  --profile <folder>  Keep keys and settings here instead of the usual place
  -h, --help          Show this help, or more about a command after its name
  -V, --version       Show the version

Exit codes: 0 done, 1 failed, 2 not understood, 3 Clippond isn't running
";

pub const DAEMON: &str = "\
Runs Clippond without a window, until it is told to stop.

Usage: clippond daemon [options]

Options:
  --profile <folder>    Keep keys and settings here instead of the usual place.
                        A new or empty folder, or one used for this before
  --name <name>         What other devices call this one
  --port <port>         Listen here [default: 48653]. If it is taken, another
                        is used and a warning printed. 0 picks any free port
  --bind <ip>           Listen on this address only [default: all of them]
  --advertise <address> Tell other devices to use this address instead of the
                        ones found. Can be repeated
  --peer <address>      Also look for paired devices here. Can be repeated
  --mdns <where>        Look for devices on: network, loopback or nowhere
                        [default: network]
  --no-mdns             The same as --mdns nowhere

An address is ip:port, or vpn:ip:port for one inside a VPN.

For testing:
  --fake-clipboard      Use a pretend clipboard, driven over the control socket
  --pasteboard <name>   Use a private clipboard instead of the usual one. On
                        macOS that is a pasteboard with this name, on Linux the
                        Wayland desktop whose socket has this full path
  --clipboard-every-ms <n>
                        On macOS, look there this often, and take every copy for
                        one that was made by hand
  --clock-skew-ms <n>   Pretend the clock is wrong by this much
";

pub const JOIN: &str = "\
Pairs with a device that is showing a link or a code.

Usage: clippond join [<link> | <address> [--code <code>]]

On the other device, open the pairing screen or run: clippond pair
The address is its IP address or name, with :port unless that is 48653.

Whatever you leave out is asked for, or read from standard input, one per line.
That keeps the link and the code out of the list of running programs:
  echo \"$LINK\" | clippond join
  echo \"$CODE\" | clippond join 192.168.1.4
";

pub const PAIR: &str = "\
Shows a link and a six-digit code, and waits until another device has used one.
Both are replaced every two minutes. Three wrong codes cancel the code but not
the link. Press Ctrl+C to give up.

Usage: clippond pair
";

pub const STATUS: &str = "\
Shows whether everything is connected.

Usage: clippond status [--json]
";

pub const DEVICES: &str = "\
Lists the paired devices with their IDs.

Usage: clippond devices [--json]
";

pub const REMOVE: &str = "\
Stops trusting a device. Your other devices will stop trusting it too.

Usage: clippond remove <name or ID>

At least the first four letters of the ID are needed.
";

pub const FETCH: &str = "\
Gets the last clip of a device. Clips older than five minutes don't come over by
themselves, and `clippond status` says when there is one.

Usage: clippond fetch <name or ID>
";

pub const WATCH: &str = "\
Shows devices coming and going and clips being delivered, but never what is in
a clip. Press Ctrl+C to stop.

Usage: clippond watch [--json]
";

pub const PAUSE: &str = "\
Stops sending and receiving until you run: clippond resume

Usage: clippond pause
";

pub const RESUME: &str = "\
Starts sending and receiving again.

Usage: clippond resume
";

pub const STOP: &str = "\
Tells the other devices goodbye and quits Clippond.

Usage: clippond stop
";
