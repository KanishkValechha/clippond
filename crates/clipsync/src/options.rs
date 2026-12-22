//! What the user typed.

use crate::{Failure, Outcome};
use clipsync_core::{engine::Mdns, net::PathAddr};
use lexopt::{Arg, Parser, ValueExt};
use std::{ffi::OsString, net::IpAddr, path::PathBuf, time::Duration};

const ADDRESS: &str = "ip:port, or vpn:ip:port";

/// The port used unless told otherwise.
pub const PORT: u16 = 48653;

const HELP: &str = "\
Copy on one device, paste on another.

Usage: clipsync [--profile <folder>] <command>

Commands:
  daemon            Run Clip Sync without a window
  status            Show whether everything is connected
  pair              Show a link and a code, and wait for another device
  join [<target>]   Pair with a device that is showing a link or a code
  devices           List the paired devices
  remove <device>   Stop trusting a device, by name or ID
  fetch <device>    Get its last clip, if that was too old to come by itself
  pause             Stop sending and receiving
  resume            Start again
  watch             Show what happens as it happens
  stop              Quit Clip Sync

Options:
  --profile <folder>  Keep keys and settings here instead of the usual place
  -h, --help          Show this help, or more about a command after its name
  -V, --version       Show the version

Exit codes: 0 done, 1 failed, 2 not understood, 3 Clip Sync isn't running
";

const DAEMON: &str = "\
Runs Clip Sync without a window, until it is told to stop.

Usage: clipsync daemon [options]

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
  --pasteboard <name>   Use a private macOS pasteboard instead of the clipboard
  --clipboard-every-ms <n>
                        Look there this often, and take every copy for one that
                        was made by hand
  --clock-skew-ms <n>   Pretend the clock is wrong by this much
";

const JOIN: &str = "\
Pairs with a device that is showing a link or a code.

Usage: clipsync join [<link> | <address> [--code <code>]]

On the other device, open the pairing screen or run: clipsync pair
The address is its IP address or name, with :port unless that is 48653.

Whatever you leave out is asked for, or read from standard input, one per line.
That keeps the link and the code out of the list of running programs:
  echo \"$LINK\" | clipsync join
  echo \"$CODE\" | clipsync join 192.168.1.4
";

const PAIR: &str = "\
Shows a link and a six-digit code, and waits until another device has used one.
Both are replaced every two minutes. Three wrong codes cancel the code but not
the link. Press Ctrl+C to give up.

Usage: clipsync pair
";

const STATUS: &str = "\
Shows whether everything is connected.

Usage: clipsync status [--json]
";

const DEVICES: &str = "\
Lists the paired devices with their IDs.

Usage: clipsync devices [--json]
";

const REMOVE: &str = "\
Stops trusting a device. Your other devices will stop trusting it too.

Usage: clipsync remove <name or ID>

At least the first four letters of the ID are needed.
";

const FETCH: &str = "\
Gets the last clip of a device. Clips older than five minutes don't come over by
themselves, and `clipsync status` says when there is one.

Usage: clipsync fetch <name or ID>
";

const WATCH: &str = "\
Shows devices coming and going and clips being delivered, but never what is in
a clip. Press Ctrl+C to stop.

Usage: clipsync watch [--json]
";

const PAUSE: &str = "\
Stops sending and receiving until you run: clipsync resume

Usage: clipsync pause
";

const RESUME: &str = "\
Starts sending and receiving again.

Usage: clipsync resume
";

const STOP: &str = "\
Tells the other devices goodbye and quits Clip Sync.

Usage: clipsync stop
";

pub struct Invocation {
    pub profile: PathBuf,
    pub action: Action,
}

pub enum Action {
    Print(String),
    Daemon(Daemon),
    Status {
        json: bool,
    },
    Pair,
    Join {
        target: Option<String>,
        code: Option<String>,
    },
    Devices {
        json: bool,
    },
    Remove {
        device: String,
    },
    Fetch {
        device: String,
    },
    Pause(bool),
    Watch {
        json: bool,
    },
    Stop,
}

pub struct Daemon {
    pub name: Option<String>,
    pub port: u16,
    pub bind: IpAddr,
    pub advertise: Vec<PathAddr>,
    pub peers: Vec<PathAddr>,
    pub mdns: Mdns,
    pub fake_clipboard: bool,
    /// None for the clipboard that people use.
    pub pasteboard: Option<String>,
    pub clipboard_every: Option<Duration>,
    pub clock_skew_ms: i64,
}

impl Default for Daemon {
    fn default() -> Self {
        Self {
            name: None,
            port: PORT,
            bind: std::net::Ipv6Addr::UNSPECIFIED.into(),
            advertise: Vec::new(),
            peers: Vec::new(),
            mdns: Mdns::On,
            fake_clipboard: false,
            pasteboard: None,
            clipboard_every: None,
            clock_skew_ms: 0,
        }
    }
}

impl From<lexopt::Error> for Failure {
    fn from(e: lexopt::Error) -> Self {
        Self::usage(match e {
            lexopt::Error::MissingValue { option: Some(o) } => format!("What should {o} be?"),
            lexopt::Error::UnexpectedOption(o) if can_repeat(&o) => {
                format!("There is no option {o} here.")
            }
            lexopt::Error::UnexpectedValue { option, .. } if can_repeat(&option) => {
                format!("{option} takes no value.")
            }
            _ => "One of the options makes no sense.".into(),
        })
    }
}

/// Whether an error may quote this. A link or a code that ended up in the wrong
/// place must not reach a log.
pub fn can_repeat(text: &str) -> bool {
    let digits = text.chars().filter(|c| !matches!(c, ' ' | '-'));
    let mut run = 0;
    let has_code = digits.into_iter().any(|c| {
        run = if c.is_ascii_digit() { run + 1 } else { 0 };
        run >= 6
    });
    !has_code && !text.contains([':', '=', '&', '?']) && text.chars().count() <= 64
}

/// The next argument, turned into what the option needs.
fn value<T: std::str::FromStr>(args: &mut Parser, option: &str, what: &str) -> Outcome<T> {
    let text = args.value()?.string().ok();
    let value = text.and_then(|t| t.parse().ok());
    value.ok_or_else(|| Failure::usage(format!("--{option} takes {what}.")))
}

/// Takes the name or ID after `remove` and the like. An ID can start with a
/// dash, and is no option then.
fn dashed(args: &mut Parser) -> Option<String> {
    let raw = args.try_raw_args()?;
    let next = raw.peek()?.to_str()?;
    let known = ["-", "--", "-h", "--help", "-V", "--version", "--profile"];
    let taken = !next.starts_with('-') || known.contains(&next) || next.starts_with("--profile=");
    if taken {
        return None;
    }
    let next = next.to_string();
    args.raw_args().ok()?.next();
    Some(next)
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Outcome<Invocation> {
    let mut args = Parser::from_iter(args);
    let mut profile = None;
    let mut command: Option<String> = None;
    let mut help = false;
    let mut json = false;
    let mut code = None;
    let mut plain = Vec::new();
    let mut daemon = Daemon::default();
    loop {
        if matches!(command.as_deref(), Some("remove" | "fetch"))
            && let Some(id) = dashed(&mut args)
        {
            plain.push(id);
            continue;
        }
        let Some(arg) = args.next()? else { break };
        let is = |c: &str| command.as_deref() == Some(c);
        match arg {
            Arg::Long("profile") => profile = Some(PathBuf::from(args.value()?)),
            Arg::Short('h') | Arg::Long("help") => help = true,
            Arg::Short('V') | Arg::Long("version") => {
                let text = concat!("clipsync ", env!("CARGO_PKG_VERSION"), "\n");
                return Ok(Invocation {
                    profile: PathBuf::new(),
                    action: Action::Print(text.into()),
                });
            }
            Arg::Long("json") if is("status") || is("devices") || is("watch") => json = true,
            Arg::Long("code") if is("join") => code = Some(args.value()?.string()?),
            Arg::Long(option) if is("daemon") => match option {
                "name" => daemon.name = Some(value(&mut args, "name", "some text")?),
                "port" => daemon.port = value(&mut args, "port", "a number up to 65535")?,
                "bind" => daemon.bind = value(&mut args, "bind", "an IP address")?,
                "advertise" => daemon
                    .advertise
                    .push(value(&mut args, "advertise", ADDRESS)?),
                "peer" => daemon.peers.push(value(&mut args, "peer", ADDRESS)?),
                "mdns" => {
                    let what = "network, loopback or nowhere";
                    daemon.mdns = match value::<String>(&mut args, "mdns", what)?.as_str() {
                        "network" => Mdns::On,
                        "loopback" => Mdns::LoopbackOnly,
                        "nowhere" => Mdns::Off,
                        _ => return Err(Failure::usage(format!("--mdns takes {what}."))),
                    };
                }
                "no-mdns" => daemon.mdns = Mdns::Off,
                "fake-clipboard" => daemon.fake_clipboard = true,
                "pasteboard" => {
                    let name: String = value(&mut args, "pasteboard", "a name")?;
                    // One of the system's would be what people copy to.
                    if name.is_empty() || name.starts_with("Apple ") {
                        let why = "--pasteboard takes a name of your own, not one of Apple's.";
                        return Err(Failure::usage(why));
                    }
                    daemon.pasteboard = Some(name);
                }
                "clipboard-every-ms" => {
                    let what = "a number of milliseconds above 0";
                    let n: std::num::NonZeroU32 = value(&mut args, "clipboard-every-ms", what)?;
                    daemon.clipboard_every = Some(Duration::from_millis(n.get().into()));
                }
                "clock-skew-ms" => {
                    daemon.clock_skew_ms = value(&mut args, "clock-skew-ms", "a whole number")?;
                }
                _ => return Err(arg.unexpected().into()),
            },
            Arg::Value(v) if command.is_none() => match v.string()? {
                h if h == "help" => help = true,
                c => command = Some(c),
            },
            Arg::Value(v) => plain.push(v.string()?),
            _ => return Err(arg.unexpected().into()),
        }
    }

    let mut plain = plain.into_iter();
    let command = command.unwrap_or_default();
    let (text, action) = match command.as_str() {
        "daemon" => (DAEMON, Action::Daemon(daemon)),
        "status" => (STATUS, Action::Status { json }),
        "pair" => (PAIR, Action::Pair),
        "join" => (
            JOIN,
            Action::Join {
                target: plain.next().filter(|t| t != "-"),
                code,
            },
        ),
        "devices" => (DEVICES, Action::Devices { json }),
        "remove" => (
            REMOVE,
            Action::Remove {
                device: plain.next().unwrap_or_default(),
            },
        ),
        "fetch" => (
            FETCH,
            Action::Fetch {
                device: plain.next().unwrap_or_default(),
            },
        ),
        "pause" => (PAUSE, Action::Pause(true)),
        "resume" => (RESUME, Action::Pause(false)),
        "watch" => (WATCH, Action::Watch { json }),
        "stop" => (STOP, Action::Stop),
        "" => (HELP, Action::Print(HELP.into())),
        // A code typed without its command is all digits.
        c if can_repeat(c) && c.starts_with(|c: char| c.is_ascii_alphabetic()) => {
            return Err(Failure::usage(format!("There is no command called {c}.")));
        }
        _ => return Err(Failure::usage("That is not a command.")),
    };
    if help {
        return Ok(Invocation {
            profile: PathBuf::new(),
            action: Action::Print(text.into()),
        });
    }
    if let Action::Daemon(Daemon {
        fake_clipboard: true,
        pasteboard: Some(_),
        ..
    }) = &action
    {
        return Err(Failure::usage(
            "--fake-clipboard and --pasteboard don't go together.",
        ));
    }
    // It also takes every copy for one made by hand, which would let two programs
    // that rewrite each other's clips go on for ever.
    if let Action::Daemon(Daemon {
        pasteboard: None,
        clipboard_every: Some(_),
        ..
    }) = &action
    {
        return Err(Failure::usage("--clipboard-every-ms needs --pasteboard."));
    }
    if let Action::Remove { device } | Action::Fetch { device } = &action
        && device.is_empty()
    {
        return Err(Failure::usage("Which device? Give its name or ID."));
    }
    if plain.next().is_some() {
        let hint = match command.as_str() {
            "remove" | "fetch" => " Put a name with spaces in quotes.",
            "join" => " A code comes after --code, in one piece.",
            _ => "",
        };
        return Err(Failure::usage(format!(
            "That is more than {command} needs.{hint}"
        )));
    }
    let profile = match profile {
        Some(p) => p,
        None => usual_profile()
            .ok_or_else(|| Failure::new("Can't find your home folder. Use --profile."))?,
    };
    if profile.exists() && !profile.is_dir() {
        let why = format!("{} is a file. --profile takes a folder.", profile.display());
        return Err(Failure::usage(why));
    }
    Ok(Invocation { profile, action })
}

fn usual_profile() -> Option<PathBuf> {
    let set = |name| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(target_os = "macos") {
        return Some(set("HOME")?.join("Library/Application Support/Clip Sync"));
    }
    // The standard says to ignore a relative path here.
    let data = set("XDG_DATA_HOME").filter(|p| p.is_absolute());
    data.or_else(|| Some(set("HOME")?.join(".local/share")))
        .map(|d| d.join("clipsync"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(line: &str) -> Outcome<Action> {
        let args = ["clipsync", "--profile", "/nowhere"]
            .into_iter()
            .chain(line.split(' '));
        parse(args.map(OsString::from)).map(|i| i.action)
    }

    #[test]
    fn every_command_has_help() {
        for c in [
            "daemon", "status", "pair", "join", "devices", "remove", "fetch", "pause", "resume",
            "watch", "stop",
        ] {
            for line in [
                format!("{c} --help"),
                format!("--help {c}"),
                format!("help {c}"),
            ] {
                let Ok(Action::Print(text)) = action(&line) else {
                    panic!("{line}")
                };
                assert!(text.contains(&format!("Usage: clipsync {c}")), "{text}");
            }
            assert!(HELP.contains(&format!("\n  {c} ")), "{c}");
        }
    }

    #[test]
    fn daemon_options() {
        let line = "daemon --port 5 --bind 127.0.0.1 --peer 127.0.0.1:6 --peer vpn:127.0.0.1:7 \
                    --no-mdns --clock-skew-ms -3600000 --fake-clipboard --name x";
        let Ok(Action::Daemon(d)) = action(line) else {
            panic!()
        };
        assert_eq!(
            (d.port, d.clock_skew_ms, d.fake_clipboard),
            (5, -3_600_000, true)
        );
        assert_eq!(d.bind, IpAddr::from([127, 0, 0, 1]));
        assert_eq!(
            d.peers.iter().map(ToString::to_string).collect::<Vec<_>>(),
            ["127.0.0.1:6", "vpn:127.0.0.1:7"]
        );
    }

    #[test]
    fn which_clipboard() {
        let apples = [
            "clipsync",
            "daemon",
            "--pasteboard",
            "Apple CFPasteboard find",
        ];
        assert!(parse(apples.map(OsString::from)).is_err());
        let of = |line: &str| {
            let Ok(Action::Daemon(d)) = action(line) else {
                panic!("{line}")
            };
            (d.fake_clipboard, d.pasteboard, d.clipboard_every)
        };
        assert_eq!(of("daemon"), (false, None, None));
        let private = of("daemon --pasteboard x --clipboard-every-ms 100");
        assert_eq!(
            private,
            (false, Some("x".into()), Some(Duration::from_millis(100)))
        );
    }

    #[test]
    fn mistakes_are_refused() {
        for line in [
            "daemon --fake-clipboard --pasteboard x",
            "daemon --pasteboard=",
            "daemon --clipboard-every-ms 100",
            "daemon --pasteboard x --clipboard-every-ms 0",
            "nonsense",
            "status --port 5",
            "status extra",
            "daemon --port banana",
            "daemon --json",
            "daemon --mdns everywhere",
            "remove",
            "remove a b",
            "help dance",
            "join a b",
            "pause --code 1",
        ] {
            assert_eq!(action(line).err().map(|f| f.code), Some(2), "{line}");
        }
    }

    #[test]
    fn an_id_may_start_with_a_dash() {
        for id in ["-abcdefg", "--bcdefg", "-hello12", "-", "plain", "-Vabcde1"] {
            for line in [
                format!("remove {id}"),
                format!("remove {id} --profile /elsewhere"),
            ] {
                let Ok(Action::Remove { device }) = action(&line) else {
                    panic!("{line}")
                };
                assert_eq!(device, id);
            }
            assert!(matches!(
                action(&format!("fetch {id}")),
                Ok(Action::Fetch { .. })
            ));
        }
        assert!(matches!(action("remove -h"), Ok(Action::Print(_))));
    }

    #[test]
    fn mistakes_never_repeat_a_link_or_a_code() {
        let link = "clipsync://pair?v=1&k=kkkk&s=ssss&a=1.2.3.4:5&e=6";
        for line in [
            link.into(),
            "123456".into(),
            format!("remove x {link}"),
            "join 1.2.3.4 123456".into(),
            "join 1.2.3.4 123 456".into(),
            "status --123456".into(),
            "status --json=123456".into(),
            format!("--{link}"),
            format!("--{link} join"),
            "daemon --port 123456".into(),
            format!("daemon --peer {link}"),
            format!("daemon --mdns {link}"),
            "--code 123456".into(),
            "status --code=123456".into(),
            "pair -123456".into(),
        ] {
            let why = action(&line).err().expect(&line).why;
            let bad = ["123", "456", "ssss", "://"]
                .iter()
                .any(|b| why.contains(b));
            assert!(!bad, "{line}: {why}");
        }
    }
}
