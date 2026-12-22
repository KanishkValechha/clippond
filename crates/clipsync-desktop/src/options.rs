//! What the app was started with. People start it with nothing. Everything here
//! is for development and tests, and means the same as for `clipsync daemon`.

use clipsync_core::{engine::Mdns, net::PathAddr};
use lexopt::{Arg, Parser, ValueExt};
use std::{ffi::OsString, net::IpAddr, path::PathBuf, time::Duration};

/// The port used unless told otherwise. `clipsync daemon` has the same.
const PORT: u16 = 48653;

const HELP: &str = "\
Clip Sync, the app. Start it without options to use it.

For development and tests. As soon as there is any option, one of the first
three has to say which clipboard to use:
  --fake-clipboard      A pretend one, driven over the control socket
  --pasteboard <name>   A private macOS pasteboard
  --real-clipboard      The one that people copy to

  --profile <folder>    Keep keys and settings here
  --name <name>         What other devices call this one
  --port <port>         Listen here. 0 picks any free port
  --bind <ip>           Listen on this address only
  --advertise <address> Tell other devices to use this address. Can be repeated
  --peer <address>      Try this address for every paired device. Can be repeated
  --mdns <where>        network, loopback or nowhere
  --no-mdns             The same as --mdns nowhere
  --clipboard-every-ms <n>  Look at the private pasteboard this often
  --clock-skew-ms <n>   Pretend the clock is wrong by this much
  --no-window           No menu bar icon and no window, ever
  --open                Open the popup at the start
  --no-focus            Never take the keyboard from the app in front
  --by-accessibility    Work an unseen popup by requests on stdin, the way a
                        screen reader would. Never takes the keyboard
  --measure <file>      Open and close the popup by itself, write how long that
                        took, and quit
  --cycles <n>          How often it does that [default: 5]
  --rest <seconds>      Before each time and at the end, measure memory and
                        idling for so long [default: 0]
";

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Which {
    Real,
    Fake,
    Private(String),
}

pub struct Options {
    pub profile: Option<PathBuf>,
    pub clipboard: Which,
    pub clipboard_every: Option<Duration>,
    pub name: Option<String>,
    pub port: u16,
    pub bind: IpAddr,
    pub advertise: Vec<PathAddr>,
    pub peers: Vec<PathAddr>,
    pub mdns: Mdns,
    pub clock_skew_ms: i64,
    pub window: bool,
    pub open: bool,
    pub focus: bool,
    pub by_accessibility: bool,
    pub measure: Option<PathBuf>,
    pub cycles: u32,
    pub rest: Duration,
}

pub enum Start {
    Run(Box<Options>),
    Print(String),
}

fn value<T: std::str::FromStr>(args: &mut Parser, option: &str) -> Result<T, String> {
    let text = args.value().ok().and_then(|v| v.string().ok());
    text.and_then(|t| t.parse().ok())
        .ok_or_else(|| format!("--{option} needs a value it can use. See --help."))
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Start, String> {
    let mut args = Parser::from_args(args);
    let mut clipboard = None;
    let mut any = false;
    let mut o = Options {
        profile: None,
        clipboard: Which::Real,
        clipboard_every: None,
        name: None,
        port: PORT,
        bind: IpAddr::from([0u16; 8]),
        advertise: Vec::new(),
        peers: Vec::new(),
        mdns: Mdns::On,
        clock_skew_ms: 0,
        window: true,
        open: false,
        focus: true,
        by_accessibility: false,
        measure: None,
        cycles: 5,
        rest: Duration::ZERO,
    };
    while let Some(arg) = args
        .next()
        .map_err(|_| "That makes no sense. See --help.")?
    {
        any = true;
        let mut choose = |which| match clipboard.replace(which) {
            None => Ok(()),
            Some(_) => Err("Choose one clipboard only.".to_string()),
        };
        let Arg::Long(option) = arg else {
            return match arg {
                Arg::Short('h') => Ok(Start::Print(HELP.into())),
                _ => Err("That is not an option. See --help.".into()),
            };
        };
        match option {
            "help" => return Ok(Start::Print(HELP.into())),
            "version" => {
                return Ok(Start::Print(
                    concat!(env!("CARGO_PKG_VERSION"), "\n").into(),
                ));
            }
            "fake-clipboard" => choose(Which::Fake)?,
            "real-clipboard" => choose(Which::Real)?,
            "pasteboard" => {
                let name: String = value(&mut args, "pasteboard")?;
                // One of the system's would be what people copy to.
                if name.is_empty() || name.starts_with("Apple ") {
                    return Err("--pasteboard takes a name of your own.".into());
                }
                choose(Which::Private(name))?;
            }
            "clipboard-every-ms" => {
                let n: std::num::NonZeroU32 = value(&mut args, "clipboard-every-ms")?;
                o.clipboard_every = Some(Duration::from_millis(n.get().into()));
            }
            "profile" => {
                o.profile = Some(
                    args.value()
                        .map_err(|_| "--profile needs a folder.")?
                        .into(),
                );
            }
            "name" => o.name = Some(value(&mut args, "name")?),
            "port" => o.port = value(&mut args, "port")?,
            "bind" => o.bind = value(&mut args, "bind")?,
            "advertise" => o.advertise.push(value(&mut args, "advertise")?),
            "peer" => o.peers.push(value(&mut args, "peer")?),
            "mdns" => {
                o.mdns = match value::<String>(&mut args, "mdns")?.as_str() {
                    "network" => Mdns::On,
                    "loopback" => Mdns::LoopbackOnly,
                    "nowhere" => Mdns::Off,
                    _ => return Err("--mdns takes network, loopback or nowhere.".into()),
                };
            }
            "no-mdns" => o.mdns = Mdns::Off,
            "clock-skew-ms" => o.clock_skew_ms = value(&mut args, "clock-skew-ms")?,
            "no-window" => o.window = false,
            "open" => o.open = true,
            "no-focus" => o.focus = false,
            "by-accessibility" => (o.by_accessibility, o.focus) = (true, false),
            "measure" => o.measure = Some(value(&mut args, "measure")?),
            "cycles" => o.cycles = value(&mut args, "cycles")?,
            "rest" => o.rest = Duration::from_secs(value(&mut args, "rest")?),
            _ => return Err("There is no such option. See --help.".into()),
        }
    }
    // A test that forgets to choose must not end up with the real one.
    if any {
        o.clipboard = clipboard.ok_or(
            "Which clipboard? Add --fake-clipboard, --pasteboard <name> or --real-clipboard.",
        )?;
        if o.profile.is_none() && o.clipboard != Which::Real {
            return Err("A pretend clipboard needs a --profile of its own.".into());
        }
    }
    if o.clipboard_every.is_some() && !matches!(o.clipboard, Which::Private(_)) {
        return Err("--clipboard-every-ms needs --pasteboard.".into());
    }
    let by_itself = o.measure.is_some() || o.by_accessibility;
    if by_itself && (o.clipboard == Which::Real || !o.window) {
        return Err("To run by itself it needs a pretend clipboard and a window.".into());
    }
    Ok(Start::Run(Box::new(o)))
}

/// Where `clipsync` looks too.
pub fn usual_profile() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty())?;
    Some(PathBuf::from(home).join("Library/Application Support/Clip Sync"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(line: &str) -> Result<Options, String> {
        match parse(line.split_whitespace().map(OsString::from))? {
            Start::Run(o) => Ok(*o),
            Start::Print(_) => Err("printed".into()),
        }
    }

    #[test]
    fn what_the_end_to_end_tests_pass() {
        let o = options(
            "--no-window --profile /tmp/x --name alpha --bind 127.0.0.1 --no-mdns \
             --fake-clipboard --port 0 --advertise 127.0.0.1:1 --advertise vpn:127.0.0.1:2",
        )
        .unwrap();
        assert_eq!(o.clipboard, Which::Fake);
        assert_eq!((o.port, o.advertise.len(), o.window), (0, 2, false));
        assert!(o.bind.is_loopback() && o.mdns == Mdns::Off);

        let o = options("--profile /tmp/x --pasteboard mine --clipboard-every-ms 20").unwrap();
        assert_eq!(o.clipboard, Which::Private("mine".into()));
        assert_eq!(o.clipboard_every, Some(Duration::from_millis(20)));
    }

    #[test]
    fn the_real_clipboard_is_never_an_accident() {
        assert_eq!(options("").unwrap().clipboard, Which::Real);
        assert_eq!(
            options("--real-clipboard --open").unwrap().clipboard,
            Which::Real
        );
        for line in [
            "--profile /tmp/x",
            "--open",
            "--no-focus --profile /tmp/x",
            "--fake-clipboard",
            "--pasteboard mine",
            "--profile /tmp/x --pasteboard",
            "--profile /tmp/x --fake-clipboard --real-clipboard",
            "--profile /tmp/x --fake-clipboard --clipboard-every-ms 5",
            "--real-clipboard --measure /tmp/y",
        ] {
            assert!(options(line).is_err(), "{line}");
        }
        let apple = ["--profile", "/tmp/x", "--pasteboard", "Apple something"];
        assert!(parse(apple.map(OsString::from)).is_err());
    }
}
