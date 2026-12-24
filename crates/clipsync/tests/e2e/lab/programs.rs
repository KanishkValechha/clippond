//! Which programs are tested. The variables are described in `main.rs`.

use super::{Daemon, process::STARTING};
use clipsync_clipboard::conformance::{OtherApp, unique_name};
use clipsync_core::control::{About, Reply, Request};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// The command line.
pub fn binary() -> PathBuf {
    path_from("CLIPSYNC_BIN", env!("CARGO_BIN_EXE_clipsync"))
}
pub(super) fn proxy() -> PathBuf {
    path_from("CLIPSYNC_PROXY", env!("CARGO_BIN_EXE_clipsync-test-proxy"))
}
/// What serves the devices. None if that is the command line's own daemon.
pub(super) fn other_daemon() -> Option<PathBuf> {
    set("CLIPSYNC_DAEMON").map(PathBuf::from)
}
pub fn is_own_daemon() -> bool {
    other_daemon().is_none()
}
/// What to call it in the results.
pub fn daemon_name() -> String {
    let name = |p: PathBuf| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    other_daemon().map_or_else(|| "daemon".into(), name)
}
/// Plays the apps that people copy from. It is built into the same folder as the
/// command line.
fn other_app() -> PathBuf {
    let beside = Path::new(env!("CARGO_BIN_EXE_clipsync")).with_file_name("clipsync-other-app");
    path_from("CLIPSYNC_OTHER_APP", beside.to_str().expect("a plain path"))
}
/// One with a private pasteboard to itself, which goes away with it.
pub fn new_other_app() -> OtherApp {
    let _alone = STARTING.lock().unwrap();
    let path = other_app();
    assert!(
        path.exists(),
        "there is no {}. Use scripts/e2e.sh",
        path.display()
    );
    OtherApp::start(&path, &unique_name())
}
/// Another one for the same pasteboard.
pub fn beside(app: &OtherApp) -> OtherApp {
    let _alone = STARTING.lock().unwrap();
    app.beside()
}
fn path_from(name: &str, or: &str) -> PathBuf {
    set(name).unwrap_or_else(|| or.into()).into()
}
pub(super) fn set(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|v| !v.is_empty())
}
pub fn results() -> Option<PathBuf> {
    set("CLIPSYNC_RESULTS").map(PathBuf::from)
}
/// Cargo runs this in a folder that nobody would guess, so a relative path
/// would lead to the wrong place.
pub fn check_paths() -> Result<(), String> {
    let all = ["BIN", "PROXY", "DAEMON", "OTHER_APP", "RESULTS"].map(|n| format!("CLIPSYNC_{n}"));
    for name in all.iter().map(String::as_str) {
        let Some(path) = set(name).map(PathBuf::from) else {
            continue;
        };
        if !path.is_absolute() {
            return Err(format!(
                "{name} must be a full path, or use scripts/e2e.sh."
            ));
        }
        let needed = if name == "CLIPSYNC_RESULTS" {
            path.parent()
        } else {
            Some(&*path)
        };
        if !needed.is_some_and(Path::exists) {
            return Err(format!("{name}: there is no {}.", path.display()));
        }
    }
    Ok(())
}

/// What the program under test says it is. The first call starts one to ask it.
pub fn about() -> &'static About {
    static ABOUT: OnceLock<About> = OnceLock::new();
    ABOUT.get_or_init(|| match Daemon::start("about").ask(Request::About) {
        Reply::About(a) => a,
        other => panic!("{other:?}"),
    })
}
