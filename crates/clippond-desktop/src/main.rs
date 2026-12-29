//! Clippond, the app: an icon in the menu bar and the popup below it.

mod app;
mod controls;
mod engine_host;
mod field;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac;
mod options;
mod popup;
mod qr;
mod quitting;
mod system;
mod theme;
mod updates;
mod words;

use clippond_core::control::{Client, ProfileLock, Request};
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use mac as platform;
use options::{Options, Start};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};

fn main() -> ExitCode {
    #[cfg(target_os = "macos")]
    if mac::update::last_step() {
        return ExitCode::SUCCESS;
    }
    let done = match options::parse(std::env::args_os().skip(1)) {
        Ok(Start::Print(text)) => {
            print!("{text}");
            Ok(())
        }
        Ok(Start::Run(o)) => platform::process::prepare(&o).and_then(|()| run(*o)),
        Err(why) => Err(why),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn run(o: Options) -> Result<(), String> {
    clippond_core::net::allow_many_connections();
    let profile = match profile(&o) {
        Ok(None) => return Ok(()),
        Ok(Some(profile)) => Ok(profile),
        // Whoever opened it from the desktop never sees what goes to stderr.
        Err(why) if o.window => Err(why),
        Err(why) => return Err(format!("Clippond can't start. {why}")),
    };
    // Enough to go on answering while a large image is being unpacked.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .on_thread_start(platform::process::hurry_this_thread)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let (tell, events) = tokio::sync::mpsc::unbounded_channel();
    let (started, stopper) = engine_host::start(&runtime, profile, &o, tell);
    app::run(o, started, events, stopper);
    Ok(())
}

/// None if the app is running already, and shows its popup now.
fn profile(o: &Options) -> Result<Option<(PathBuf, ProfileLock)>, String> {
    let dir = o
        .profile_folder()
        .ok_or("It can't find your home folder.")?;
    Ok(lock(&dir, o)?.map(|lock| (dir, lock)))
}

/// None if the app is running already. Then that one shows its popup, or asks about
/// the link. After a login nobody has asked for the popup, so it stays shut.
fn lock(dir: &Path, o: &Options) -> Result<Option<ProfileLock>, String> {
    let request = match &o.link {
        Some(link) => Request::OpenLink(link.clone()),
        None if o.at_login => Request::About,
        None => Request::Show,
    };
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let lock = ProfileLock::take(dir).map_err(|e| format!("Its folder can't be used: {e}."))?;
        if lock.is_some() {
            return Ok(lock);
        }
        // It may be starting or quitting at this moment, and not listen.
        if let Ok(Some(mut other)) = Client::connect(dir) {
            match other.ask(&request) {
                Ok(_) => return Ok(None),
                // It listens, but was started without a window.
                Err(e) if e.kind() == ErrorKind::Other => {
                    return Err("It is already running, but was started without a window.".into());
                }
                Err(_) => {}
            }
        }
        if Instant::now() > until {
            return Err(format!(
                "Another Clippond is running and doesn't answer. {}",
                platform::process::QUIT_THE_OTHER
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
