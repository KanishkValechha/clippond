//! What the user typed.

mod daemon;
mod help;
#[cfg(test)]
mod tests;

pub use daemon::{Daemon, PORT};

use crate::{Failure, Outcome};
use lexopt::{Arg, Parser, ValueExt};
use std::{ffi::OsString, path::PathBuf};

pub struct Invocation {
    pub profile: PathBuf,
    pub action: Action,
}

impl Invocation {
    /// Only prints something, which needs no profile.
    fn print(text: &str) -> Self {
        Self {
            profile: PathBuf::new(),
            action: Action::Print(text.into()),
        }
    }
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
                return Ok(Invocation::print(text));
            }
            Arg::Long("json") if is("status") || is("devices") || is("watch") => json = true,
            Arg::Long("code") if is("join") => code = Some(args.value()?.string()?),
            Arg::Long(option) if is("daemon") => {
                let option = option.to_string();
                daemon.set(&option, &mut args)?;
            }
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
        "daemon" => (help::DAEMON, Action::Daemon(daemon)),
        "status" => (help::STATUS, Action::Status { json }),
        "pair" => (help::PAIR, Action::Pair),
        "join" => {
            let target = plain.next().filter(|t| t != "-");
            (help::JOIN, Action::Join { target, code })
        }
        "devices" => (help::DEVICES, Action::Devices { json }),
        "remove" => {
            let device = plain.next().unwrap_or_default();
            (help::REMOVE, Action::Remove { device })
        }
        "fetch" => {
            let device = plain.next().unwrap_or_default();
            (help::FETCH, Action::Fetch { device })
        }
        "pause" => (help::PAUSE, Action::Pause(true)),
        "resume" => (help::RESUME, Action::Pause(false)),
        "watch" => (help::WATCH, Action::Watch { json }),
        "stop" => (help::STOP, Action::Stop),
        "" => (help::HELP, Action::Print(help::HELP.into())),
        // A code typed without its command is all digits.
        c if can_repeat(c) && c.starts_with(|c: char| c.is_ascii_alphabetic()) => {
            return Err(Failure::usage(format!("There is no command called {c}.")));
        }
        _ => return Err(Failure::usage("That is not a command.")),
    };
    if help {
        return Ok(Invocation::print(text));
    }
    match &action {
        Action::Daemon(daemon) => daemon.check()?,
        Action::Remove { device } | Action::Fetch { device } if device.is_empty() => {
            return Err(Failure::usage("Which device? Give its name or ID."));
        }
        _ => {}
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
    let profile = profile_folder(profile)?;
    Ok(Invocation { profile, action })
}

/// The profile's folder, which may not be there yet.
fn profile_folder(chosen: Option<PathBuf>) -> Outcome<PathBuf> {
    let profile = chosen
        .or_else(usual_profile)
        .ok_or_else(|| Failure::new("Can't find your home folder. Use --profile."))?;
    if profile.exists() && !profile.is_dir() {
        let why = format!("{} is a file. --profile takes a folder.", profile.display());
        return Err(Failure::usage(why));
    }
    Ok(profile)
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
