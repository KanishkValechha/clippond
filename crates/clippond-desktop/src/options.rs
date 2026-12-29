//! What the app was started with. People start it with nothing. Everything here
//! is for development and tests, and means the same as for `clippond daemon`.

use crate::popup;
use clippond_core::{engine::Mdns, net::PathAddr};
use clippond_update::is_for_a_test;
use lexopt::{Arg, Parser, ValueExt};
use std::{
    ffi::{OsStr, OsString},
    net::IpAddr,
    num::NonZeroU32,
    path::PathBuf,
    str::FromStr,
    time::Duration,
};

/// The port used unless told otherwise. `clippond daemon` has the same.
pub const PORT: u16 = 48653;

fn help() -> String {
    HELP.replace("PASTEBOARD_LINE", PASTEBOARD_HELP)
        .replace("SYSTEM_LINES", SYSTEM_HELP)
}

#[cfg(target_os = "macos")]
const PASTEBOARD_HELP: &str = "  --pasteboard <name>   A private macOS pasteboard\n";
#[cfg(target_os = "linux")]
const PASTEBOARD_HELP: &str =
    "  --pasteboard <socket> The clipboard of a private Wayland desktop\n";

#[cfg(target_os = "macos")]
const SYSTEM_HELP: &str = "
  --clipboard-every-ms <n>  Look at the private pasteboard this often
  --by-accessibility    Work an unseen popup by requests on stdin, the way a
                        screen reader would. Never takes the keyboard
";
#[cfg(target_os = "linux")]
const SYSTEM_HELP: &str = "

What a desktop starts it with. Neither needs a clipboard to be chosen:
  --at-login            Start without the popup
  clippond:<link>       Ask whether to pair with what the link leads to
";

const HELP: &str = "\
Clippond, the app. Start it without options to use it.

For development and tests. As soon as there is any option, one of the first three
has to say which clipboard to use:
  --fake-clipboard      A pretend one, driven over the control socket
PASTEBOARD_LINE  --real-clipboard      The one that people copy to

  --profile <folder>    Keep keys and settings here
  --name <name>         What other devices call this one
  --port <port>         Listen here. 0 picks any free port
  --bind <ip>           Listen on this address only
  --advertise <address> Tell other devices to use this address. Can be repeated
  --peer <address>      Try this address for every paired device. Can be repeated
  --mdns <where>        network, loopback or nowhere
  --no-mdns             The same as --mdns nowhere
  --clock-skew-ms <n>   Pretend the clock is wrong by this much
  --no-window           No icon and no window, ever
  --open                Open the popup at the start
  --no-focus            Never take the keyboard from the app in front
  --measure <file>      Open and close the popup by itself, write how long that
                        took, and quit
  --cycles <n>          How often it does that [default: 5]
  --rest <seconds>      Before each time and at the end, measure memory and
                        idling for so long [default: 0]SYSTEM_LINES";

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ClipboardChoice {
    Real,
    Fake,
    Private(String),
}

pub struct Options {
    pub profile: Option<PathBuf>,
    pub clipboard: ClipboardChoice,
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
    /// The system opened it after a login.
    pub at_login: bool,
    /// A pairing link to ask about.
    pub link: Option<String>,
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

impl Default for Options {
    fn default() -> Self {
        Self {
            profile: None,
            clipboard: ClipboardChoice::Real,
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
            at_login: false,
            link: None,
            focus: true,
            by_accessibility: false,
            measure: None,
            cycles: 5,
            rest: Duration::ZERO,
        }
    }
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Start, String> {
    let mut args = Parser::from_args(args);
    let mut o = Options::default();
    let mut any = false;
    let mut clipboard = None;
    while let Some(arg) = args
        .next()
        .map_err(|_| "That makes no sense. See --help.")?
    {
        let option = match arg {
            // These two come with everyday use. macOS has other ways to say them, and
            // the first is there only after an update.
            Arg::Long("at-login") => {
                o.at_login = true;
                continue;
            }
            Arg::Value(link) if cfg!(target_os = "linux") && is_link(&link) => {
                o.link = link.into_string().ok();
                continue;
            }
            Arg::Long("help") | Arg::Short('h') => return Ok(Start::Print(help())),
            Arg::Long("version") => {
                let version = concat!(env!("CARGO_PKG_VERSION"), "\n");
                return Ok(Start::Print(version.into()));
            }
            Arg::Long(option) => option.to_string(),
            _ => return Err("That is not an option. See --help.".into()),
        };
        any = true;
        match clipboard_choice(&option, &mut args)? {
            Some(choice) => {
                if clipboard.replace(choice).is_some() {
                    return Err("Choose one clipboard only.".into());
                }
            }
            None => o.set(&option, &mut args)?,
        }
    }
    // A test that forgets to choose must not end up with the real one.
    if any {
        o.clipboard = clipboard.ok_or(
            "Which clipboard? Add --fake-clipboard, --pasteboard <name> or --real-clipboard.",
        )?;
    }
    o.check(is_for_a_test())?;
    Ok(Start::Run(Box::new(o)))
}

/// The same again for the version that takes over from this one. The popup stays
/// shut, and a link has been asked about.
pub fn for_a_restart(args: impl Iterator<Item = OsString>) -> Vec<OsString> {
    const QUIETLY: &str = "--at-login";
    let kept = args.filter(|a| !is_link(a) && a != QUIETLY && a != "--open");
    kept.chain([QUIETLY.into()]).collect()
}

fn is_link(value: &OsStr) -> bool {
    value.to_str().is_some_and(popup::is_link)
}

/// None if this option is about something else.
fn clipboard_choice(option: &str, args: &mut Parser) -> Result<Option<ClipboardChoice>, String> {
    Ok(Some(match option {
        "fake-clipboard" => ClipboardChoice::Fake,
        "real-clipboard" => ClipboardChoice::Real,
        "pasteboard" => {
            let name: String = value(args, option)?;
            // One of the system's would be what people copy to.
            if name.is_empty() || (cfg!(target_os = "macos") && name.starts_with("Apple ")) {
                return Err("--pasteboard takes a name of your own.".into());
            }
            ClipboardChoice::Private(name)
        }
        _ => return Ok(None),
    }))
}

impl Options {
    /// Takes the option of this name, whose value may come next.
    fn set(&mut self, option: &str, args: &mut Parser) -> Result<(), String> {
        match option {
            "clipboard-every-ms" => {
                let n: NonZeroU32 = value(args, option)?;
                self.clipboard_every = Some(Duration::from_millis(n.get().into()));
            }
            "profile" => {
                let folder = args.value().map_err(|_| "--profile needs a folder.")?;
                self.profile = Some(folder.into());
            }
            "name" => self.name = Some(value(args, option)?),
            "port" => self.port = value(args, option)?,
            "bind" => self.bind = value(args, option)?,
            "advertise" => self.advertise.push(value(args, option)?),
            "peer" => self.peers.push(value(args, option)?),
            "mdns" => {
                self.mdns = match value::<String>(args, option)?.as_str() {
                    "network" => Mdns::On,
                    "loopback" => Mdns::LoopbackOnly,
                    "nowhere" => Mdns::Off,
                    _ => return Err("--mdns takes network, loopback or nowhere.".into()),
                };
            }
            "no-mdns" => self.mdns = Mdns::Off,
            "clock-skew-ms" => self.clock_skew_ms = value(args, option)?,
            "no-window" => self.window = false,
            "open" => self.open = true,
            "no-focus" => self.focus = false,
            #[cfg(target_os = "macos")]
            "by-accessibility" => (self.by_accessibility, self.focus) = (true, false),
            "measure" => self.measure = Some(value(args, option)?),
            "cycles" => self.cycles = value(args, option)?,
            "rest" => self.rest = Duration::from_secs(value(args, option)?),
            _ => return Err("There is no such option. See --help.".into()),
        }
        Ok(())
    }

    /// None if this user has no home.
    pub fn profile_folder(&self) -> Option<PathBuf> {
        self.profile.clone().or_else(usual_profile)
    }

    /// Whether the options go together, and with what this program was built for.
    fn check(&self, for_a_test: bool) -> Result<(), String> {
        let real = self.clipboard == ClipboardChoice::Real;
        // The system starts it after an update. If the options were lost on the way, it
        // would take the clipboard and the profile of whoever runs the test.
        if real && for_a_test {
            return Err("This one is for tests and never uses the real clipboard.".into());
        }
        if self.profile.is_none() && !real {
            return Err("A pretend clipboard needs a --profile of its own.".into());
        }
        if self.clipboard_every.is_some() && !cfg!(target_os = "macos") {
            return Err("--clipboard-every-ms is for macOS.".into());
        }
        if self.clipboard_every.is_some() && !matches!(self.clipboard, ClipboardChoice::Private(_))
        {
            return Err("--clipboard-every-ms needs --pasteboard.".into());
        }
        let by_itself = self.measure.is_some() || self.by_accessibility;
        if by_itself && (real || !self.window) {
            return Err("To run by itself it needs a pretend clipboard and a window.".into());
        }
        Ok(())
    }
}

fn value<T: FromStr>(args: &mut Parser, option: &str) -> Result<T, String> {
    let text = args.value().ok().and_then(|v| v.string().ok());
    text.and_then(|t| t.parse().ok())
        .ok_or_else(|| format!("--{option} needs a value it can use. See --help."))
}

/// Where `clippond` looks too.
fn usual_profile() -> Option<PathBuf> {
    let set = |name| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(target_os = "macos") {
        return Some(set("HOME")?.join("Library/Application Support/Clippond"));
    }
    // The standard says to ignore a relative path here.
    let data = set("XDG_DATA_HOME").filter(|p| p.is_absolute());
    data.or_else(|| Some(set("HOME")?.join(".local/share")))
        .map(|d| d.join("clippond"))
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
        assert_eq!(o.clipboard, ClipboardChoice::Fake);
        assert_eq!((o.port, o.advertise.len(), o.window), (0, 2, false));
        assert!(o.bind.is_loopback() && o.mdns == Mdns::Off);

        let o = options("--profile /tmp/x --pasteboard mine").unwrap();
        assert_eq!(o.clipboard, ClipboardChoice::Private("mine".into()));
        let o = options("--profile /tmp/x --pasteboard mine --clipboard-every-ms 20").ok();
        let every = o.and_then(|o| o.clipboard_every);
        let macos = cfg!(target_os = "macos");
        assert_eq!(every, macos.then_some(Duration::from_millis(20)));
    }

    #[test]
    fn the_real_clipboard_is_never_an_accident() {
        assert_eq!(options("").unwrap().clipboard, ClipboardChoice::Real);
        assert_eq!(
            options("--real-clipboard --open").unwrap().clipboard,
            ClipboardChoice::Real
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
        for line in ["", "--real-clipboard"] {
            assert!(options(line).unwrap().check(true).is_err(), "{line}");
        }
        let test = options("--profile /tmp/x --fake-clipboard").unwrap();
        assert!(test.check(true).is_ok());
        #[cfg(target_os = "macos")]
        {
            let apple = ["--profile", "/tmp/x", "--pasteboard", "Apple something"];
            assert!(parse(apple.map(OsString::from)).is_err());
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn what_a_desktop_starts_it_with() {
        let o = options("--at-login").unwrap();
        assert!(o.at_login && o.clipboard == ClipboardChoice::Real);
        let o = options("clippond://pair?v=1").unwrap();
        assert_eq!(o.link.as_deref(), Some("clippond://pair?v=1"));
        assert_eq!(o.clipboard, ClipboardChoice::Real);
        assert!(options("https://example.com").is_err());
        // Beside these, a test still has to choose.
        assert!(options("--at-login --open").is_err());
        assert!(options("clippond://pair --profile /tmp/x").is_err());
    }

    #[test]
    fn another_version_starts_as_this_one_did_but_quietly() {
        let again = |line: &str| {
            let args = line.split_whitespace().map(OsString::from);
            for_a_restart(args).join(OsStr::new(" "))
        };
        assert_eq!(again(""), "--at-login");
        assert_eq!(again("--at-login"), "--at-login");
        assert_eq!(again("clippond://pair?v=1"), "--at-login");
        let test = "--fake-clipboard --profile /tmp/x --open";
        assert_eq!(again(test), "--fake-clipboard --profile /tmp/x --at-login");
        assert!(options(again(test).to_str().unwrap()).unwrap().at_login);
    }

    #[test]
    fn help_is_complete() {
        let help = help();
        assert!(!help.contains("_LINE") && help.ends_with('\n'), "{help}");
    }
}
