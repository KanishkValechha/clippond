//! `clipsync`: the command line, and the daemon without a window.

mod daemon;
mod options;
mod show;

use clipsync_core::{
    api::{Command, Device, DeviceState, Event, PairingAttempt, PairingError, Stage, View},
    control::{self, Client, Reply, Request},
    identity::DeviceId,
    pairing::PairLink,
};
use options::{Action, Invocation};
use std::{
    io::{self, BufRead, IsTerminal, Write},
    path::Path,
    process::ExitCode,
    time::{Duration, Instant},
};

/// How long the app may take to act on a request.
const PATIENCE: Duration = Duration::from_secs(5);

/// Why a command failed, and the exit code for it.
pub struct Failure {
    code: u8,
    why: String,
}

impl Failure {
    fn new(why: impl Into<String>) -> Self {
        Self {
            code: 1,
            why: why.into(),
        }
    }
    fn usage(why: impl Into<String>) -> Self {
        Self {
            code: 2,
            why: why.into(),
        }
    }
    fn not_running() -> Self {
        Self {
            code: 3,
            why: "Clip Sync isn't running. Start it with: clipsync daemon".into(),
        }
    }
}

impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Self {
        Self::new(match e.kind() {
            io::ErrorKind::TimedOut => "Clip Sync is running but isn't answering.".into(),
            io::ErrorKind::UnexpectedEof => "Clip Sync quit before it answered.".into(),
            _ => e.to_string(),
        })
    }
}

type Outcome<T = ()> = Result<T, Failure>;

fn main() -> ExitCode {
    let done = options::parse(std::env::args_os()).and_then(run);
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(f) => {
            eprintln!("{}", f.why);
            if f.code == 2 {
                eprintln!("For help, run: clipsync --help");
            }
            ExitCode::from(f.code)
        }
    }
}

fn run(Invocation { profile, action }: Invocation) -> Outcome {
    let dir = profile.as_path();
    if !matches!(action, Action::Daemon(_)) {
        // End quietly when `| head` has seen enough. Rust would panic.
        // SAFETY: nothing else in this process deals with signals.
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    }
    match action {
        Action::Print(text) => print!("{text}"),
        Action::Daemon(o) => return daemon::run(dir, o),
        Action::Status { json } => {
            let v = connect(dir)?.view()?;
            if json {
                show::json(v)
            } else {
                show::status(&v)
            }
        }
        Action::Devices { json } => {
            let v = connect(dir)?.view()?;
            if json {
                show::json_devices(&v)
            } else {
                show::devices(&v)
            }
        }
        Action::Pair => return pair(dir),
        Action::Join { target, code } => return join(dir, target, code),
        Action::Remove { device } => return remove(dir, &device),
        Action::Fetch { device } => return fetch(dir, &device),
        Action::Pause(paused) => {
            let mut watch = watch(dir, &Request::Watch)?;
            tell(dir, Command::SetPaused { paused })?;
            until(&mut watch, |v| (v.paused == paused).then_some(()))?;
            println!("{}", if paused { "Paused." } else { "Syncing again." });
        }
        Action::Watch { json } => {
            let mut shown = show::Changes::default();
            follow(dir, |reply| {
                if json {
                    show::json_reply(reply)
                } else {
                    shown.print(reply)
                }
            })?;
            if !json {
                println!("Clip Sync has quit.");
            }
        }
        Action::Stop => return stop(dir),
    }
    Ok(())
}

fn connect(dir: &Path) -> Outcome<Client> {
    Client::connect(dir)?.ok_or_else(Failure::not_running)
}

fn watch(dir: &Path, request: &Request) -> Outcome<Client> {
    let mut c = connect(dir)?;
    c.send(request)?;
    Ok(c)
}

fn tell(dir: &Path, command: Command) -> Outcome {
    connect(dir)?.ask(&Request::Do(command))?;
    Ok(())
}

/// Passes on everything the app reports, until it quits.
fn follow(dir: &Path, mut tell: impl FnMut(Reply)) -> Outcome {
    let mut watch = watch(dir, &Request::Watch)?;
    let mut again = false;
    loop {
        while let Some(reply) = watch.next(None)? {
            if std::mem::take(&mut again) {
                eprintln!("This fell behind and missed some news. Going on from here.");
            }
            tell(reply);
        }
        // It hangs up on whoever is too slow, as well as when it quits.
        let Some(next) = Client::connect(dir)? else {
            return Ok(());
        };
        watch = next;
        // Fails if it quit just now, and then the next look tells.
        again = watch.send(&Request::Watch).is_ok();
    }
}

/// The next view. With no limit it waits for as long as it takes.
fn next_view(watch: &mut Client, by: Option<Instant>) -> Outcome<View> {
    loop {
        let left = match by {
            Some(by) => Some(
                by.checked_duration_since(Instant::now())
                    .filter(|d| !d.is_zero())
                    .ok_or(io::Error::from(io::ErrorKind::TimedOut))?,
            ),
            None => None,
        };
        match watch.next(left)? {
            Some(Reply::View(v)) => return Ok(*v),
            Some(_) => {}
            None => return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()),
        }
    }
}

fn until<T>(watch: &mut Client, f: impl Fn(&View) -> Option<T>) -> Outcome<T> {
    let by = Instant::now() + PATIENCE;
    loop {
        if let Some(t) = f(&next_view(watch, Some(by))?) {
            return Ok(t);
        }
    }
}

/// Shows the link and the code until a device has used one of them.
fn pair(dir: &Path) -> Outcome {
    let mut watch = watch(dir, &Request::Pair)?;
    let first = next_view(&mut watch, Some(Instant::now() + PATIENCE))?;
    // A device can be paired again, so go by the notice and not by the list.
    let newest = |v: &View| v.notices.iter().map(|n| n.id).max().unwrap_or(0);
    let seen = newest(&first);
    let mut shown = None;
    let mut view = first;
    loop {
        use clipsync_core::api::NoticeKind::DeviceAdded;
        let added = view
            .notices
            .iter()
            .filter(|n| n.id > seen)
            .find_map(|n| match &n.kind {
                DeviceAdded { name, by: None, .. } => Some(name),
                _ => None,
            });
        if let Some(name) = added {
            println!("Paired with {name}.");
            return Ok(());
        }
        match &view.pairing {
            Some(offer) if view.pairing != shown => show::offer(offer, shown.as_ref()),
            None if shown.is_some() => {
                return Err(Failure::new(
                    "Pairing was closed before another device joined.",
                ));
            }
            _ => {}
        }
        shown = view.pairing.clone();
        view = next_view(&mut watch, None)?;
    }
}

fn join(dir: &Path, target: Option<String>, code: Option<String>) -> Outcome {
    // Before asking the user to type anything.
    drop(connect(dir)?);
    let target = match target {
        Some(t) => t,
        None => ask("Link or address from the other device: ")?,
    };
    let command = if target.contains("://") {
        if code.is_some() {
            return Err(Failure::usage("A link needs no code."));
        }
        if target.parse::<PairLink>().is_err() {
            return Err(Failure::new(show::pairing_error(PairingError::BadLink)));
        }
        Command::PairWithLink { link: target }
    } else {
        let target = with_port(&target).ok_or_else(|| {
            Failure::usage(
                "That is not a link, or an address like 192.168.1.4 or 192.168.1.4:48653.",
            )
        })?;
        let code = match code {
            Some(c) => c,
            None => ask("Code from the other device: ")?,
        };
        let code: String = code
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .collect();
        if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Failure::usage("The code is six digits."));
        }
        Command::PairWithCode { target, code }
    };

    // The view may still show how an earlier attempt went.
    let mut watch = watch(dir, &Request::Watch)?;
    tell(dir, Command::CancelPairing)?;
    until(&mut watch, |v| v.attempt.is_none().then_some(()))?;
    tell(dir, command)?;
    loop {
        // The app has time limits of its own for each step.
        let v = next_view(&mut watch, Some(Instant::now() + Duration::from_secs(30)))?;
        match v.attempt {
            Some(PairingAttempt::Paired { name, .. }) => {
                println!("Paired with {name}.");
                return Ok(());
            }
            Some(PairingAttempt::Failed { why }) => {
                return Err(Failure::new(show::pairing_error(why)));
            }
            Some(PairingAttempt::Connecting) | None => {}
        }
    }
}

/// Reads one line, with a prompt if a person is there to see it.
fn ask(prompt: &str) -> Outcome<String> {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        eprint!("{prompt}");
        io::stderr().flush()?;
    }
    let mut line = String::new();
    stdin.lock().read_line(&mut line)?;
    match line.trim() {
        "" => Err(Failure::usage("Nothing was entered.")),
        l => Ok(l.to_string()),
    }
}

/// An address without a port gets the usual one. None if it can't be one.
fn with_port(target: &str) -> Option<String> {
    use std::net::{IpAddr, SocketAddr};
    // Which kind of route it is makes no difference to pairing.
    let target = target.strip_prefix("vpn:").unwrap_or(target);
    if target.parse::<SocketAddr>().is_ok() {
        return Some(target.into());
    }
    let bare = target
        .strip_prefix('[')
        .and_then(|t| t.strip_suffix(']'))
        .unwrap_or(target);
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return Some(SocketAddr::from((ip, options::PORT)).to_string());
    }
    let (host, port) = match target.split_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (target, options::PORT),
    };
    let fits = |c: char| c.is_alphanumeric() || matches!(c, '-' | '.' | '_');
    // All digits and dots is an address with a mistake in it.
    let is_name = host.chars().all(fits) && host.contains(char::is_alphabetic);
    is_name.then(|| format!("{host}:{port}"))
}

fn remove(dir: &Path, which: &str) -> Outcome {
    let mut watch = watch(dir, &Request::Watch)?;
    let v = next_view(&mut watch, Some(Instant::now() + PATIENCE))?;
    let (id, name) = pick(&v.devices, which)?;
    tell(
        dir,
        Command::RemoveDevice {
            device: id,
            and_introduced: false,
        },
    )?;
    until(&mut watch, |v| {
        v.devices.iter().all(|d| d.id != id).then_some(())
    })?;
    println!("Removed {name}. Your other devices will stop trusting it too.");
    Ok(())
}

/// Asks a device for the clip it had, however old.
fn fetch(dir: &Path, which: &str) -> Outcome {
    let mut watch = watch(dir, &Request::Watch)?;
    let v = next_view(&mut watch, Some(Instant::now() + PATIENCE))?;
    let (id, name) = pick(&v.devices, which)?;
    let device = v.devices.iter().find(|d| d.id == id);
    if device.is_some_and(|d| d.state != DeviceState::Connected) {
        return Err(Failure::new(format!("{name} isn't connected.")));
    }
    if device.is_some_and(|d| !d.has_older_clip) {
        return Err(Failure::new(format!(
            "{name} has nothing older that you don't have."
        )));
    }
    tell(dir, Command::GetLastClip { device: id })?;
    let by = Instant::now() + Duration::from_secs(60);
    loop {
        let left = by
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(1));
        match watch.next(Some(left)) {
            Ok(Some(Reply::Event(Event::Trace {
                stage: Stage::Written,
                peer,
                ..
            }))) if peer == Some(id) => {
                println!("Got it from {name}. It is on this device's clipboard.");
                return Ok(());
            }
            Ok(Some(_)) => {}
            Ok(None) => return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()),
            Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                return Err(Failure::new(format!("{name} did not send it.")));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// Finds a device by its name, or by the start of its ID.
fn pick(devices: &[Device], which: &str) -> Outcome<(DeviceId, String)> {
    let named: Vec<_> = devices
        .iter()
        .filter(|d| d.name.to_lowercase() == which.to_lowercase())
        .collect();
    let found = if named.is_empty() && which.len() >= 4 {
        devices
            .iter()
            .filter(|d| d.id.to_text().starts_with(which))
            .collect()
    } else {
        named
    };
    let asked = if options::can_repeat(which) {
        which
    } else {
        "that"
    };
    match found[..] {
        [d] => Ok((d.id, d.name.clone())),
        [] => Err(Failure::new(format!(
            "No paired device is called {asked}. To see them all, run: clipsync devices"
        ))),
        _ => Err(Failure::new(format!(
            "More than one device is called {asked}. Use the ID shown by: clipsync devices"
        ))),
    }
}

fn stop(dir: &Path) -> Outcome {
    tell(dir, Command::Shutdown)?;
    let start = Instant::now();
    // So that it can be started again as soon as this returns.
    while control::is_running(dir) {
        if start.elapsed() > PATIENCE {
            return Err(Failure::new("Clip Sync is taking a long time to quit."));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("Stopped.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clipsync_core::api::DeviceState;

    #[test]
    fn addresses_get_the_usual_port() {
        for (given, want) in [
            ("192.168.1.4", "192.168.1.4:48653"),
            ("192.168.1.4:5", "192.168.1.4:5"),
            ("fd00::1", "[fd00::1]:48653"),
            ("[fd00::1]", "[fd00::1]:48653"),
            ("[fd00::1]:5", "[fd00::1]:5"),
            ("studio.local", "studio.local:48653"),
            ("studio.local:5", "studio.local:5"),
            ("vpn:100.64.0.1", "100.64.0.1:48653"),
            ("vpn:100.64.0.1:5", "100.64.0.1:5"),
            ("vpn:[fd7a::1]:5", "[fd7a::1]:5"),
        ] {
            assert_eq!(with_port(given).as_deref(), Some(want));
        }
        for wrong in [
            "",
            "vpn:",
            ":5",
            "1.2.3",
            "1.2.3.4:99999",
            "a:b:c",
            "two words",
            "123456",
        ] {
            assert_eq!(with_port(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_device_is_found_by_name_or_id() {
        let device = |n: u8, name: &str| Device {
            id: DeviceId([n; 32]),
            name: name.into(),
            platform: String::new(),
            state: DeviceState::Connected,
            reason: None,
            path: None,
            rtt_us: None,
            last_contact_ms: None,
            paused: false,
            has_older_clip: false,
            introduced_by: None,
            introduced: Vec::new(),
            why: None,
        };
        let all = [
            device(1, "Studio"),
            device(2, "Laptop"),
            device(3, "laptop"),
        ];
        let id = |which: &str| pick(&all, which).ok().map(|(id, _)| id);
        assert_eq!(id("studio"), Some(all[0].id));
        assert_eq!(id(&all[1].id.to_text()[..8]), Some(all[1].id));
        // Two answer to this name, and an ID needs a few letters.
        assert_eq!(id("laptop"), None);
        assert_eq!(id(&all[1].id.to_text()[..2]), None);
        assert_eq!(id("phone"), None);
    }
}
