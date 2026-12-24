//! `clipsync`: the command line, and the daemon without a window.

mod connection;
mod daemon;
mod devices;
mod options;
mod pairing;
mod show;

use clipsync_core::{
    api::Command,
    control::{self, Request},
};
use connection::{PATIENCE, connect, follow, tell, until, watch};
use options::{Action, Invocation};
use std::{
    io,
    path::Path,
    process::ExitCode,
    time::{Duration, Instant},
};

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
        Action::Pair => return pairing::pair(dir),
        Action::Join { target, code } => return pairing::join(dir, target, code),
        Action::Remove { device } => return devices::remove(dir, &device),
        Action::Fetch { device } => return devices::fetch(dir, &device),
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
