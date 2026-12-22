//! Clip Sync, the app: a menu bar icon and the popup below it.

mod app;
mod by_accessibility;
mod controls;
mod engine;
mod field;
mod mac;
mod measure;
mod options;
mod popup;
mod qr;
mod quitting;
mod system;
#[cfg(test)]
mod tests;
mod theme;
mod words;

use clipsync_core::control::{Client, ProfileLock, Request};
use options::{Options, Start};
use std::{
    io::ErrorKind,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};

fn main() -> ExitCode {
    keep_no_large_blocks();
    let done = match options::parse(std::env::args_os().skip(1)) {
        Ok(Start::Print(text)) => {
            print!("{text}");
            Ok(())
        }
        Ok(Start::Run(o)) => run(*o),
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

/// macOS keeps freed blocks of the size of an image for later, about 30 MB after a
/// few of them. Its allocator looks at this variable once, before `main`. Started
/// from Finder the app has it from its Info.plist. Otherwise it starts over here,
/// as the same process.
fn keep_no_large_blocks() {
    const NAME: &str = "MallocLargeCache";
    if std::env::var_os(NAME).is_some() {
        return;
    }
    if let Ok(me) = std::env::current_exe() {
        // Comes back only if it fails, and then it does without.
        let _ = std::process::Command::new(me)
            .args(std::env::args_os().skip(1))
            .env(NAME, "0")
            .exec();
    }
}

fn run(o: Options) -> Result<(), String> {
    clipsync_core::net::allow_many_connections();
    let profile = match profile(&o) {
        Ok(None) => return Ok(()),
        Ok(Some(profile)) => Ok(profile),
        // Whoever opened it in Finder never sees what goes to stderr.
        Err(why) if o.window => Err(why),
        Err(why) => return Err(format!("Clip Sync can't start. {why}")),
    };
    // Enough to go on answering while a large image is being unpacked.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .on_thread_start(|| {
            // Someone is waiting for what these do. By default a busy computer
            // lets them wait for tens of milliseconds.
            // SAFETY: it changes this thread and nothing else.
            unsafe {
                libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INITIATED, 0);
            }
        })
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let (tell, news) = tokio::sync::mpsc::unbounded_channel();
    let (started, stopper) = engine::start(&runtime, profile, &o, tell);
    app::run(o, started, news, stopper);
    Ok(())
}

/// None if the app is running already, and shows its popup now.
fn profile(o: &Options) -> Result<Option<(PathBuf, ProfileLock)>, String> {
    let dir = o.profile.clone().or_else(options::usual_profile);
    let dir = dir.ok_or("It can't find your home folder.")?;
    Ok(lock(&dir)?.map(|lock| (dir, lock)))
}

/// None if the app is running already. Then that one shows its popup.
fn lock(dir: &Path) -> Result<Option<ProfileLock>, String> {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let lock = ProfileLock::take(dir).map_err(|e| format!("Its folder can't be used: {e}."))?;
        if lock.is_some() {
            return Ok(lock);
        }
        // It may be starting or quitting at this moment, and not listen.
        if let Ok(Some(mut other)) = Client::connect(dir) {
            match other.ask(&Request::Show) {
                Ok(_) => return Ok(None),
                // It listens, but was started without a window.
                Err(e) if e.kind() == ErrorKind::Other => {
                    return Err("It is already running, but was started without a window.".into());
                }
                Err(_) => {}
            }
        }
        if Instant::now() > until {
            return Err(
                "Another Clip Sync is running and doesn't answer. Quit that one in \
                 Activity Monitor, then open this one again."
                    .into(),
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
