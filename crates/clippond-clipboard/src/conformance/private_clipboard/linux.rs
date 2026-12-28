//! Desktops that nobody can see, each with a clipboard. They run only under
//! `scripts/private-desktop.sh`, so that nothing leads to the user's own.

use crate::linux::display::in_private_desktop;
use std::{
    io::{BufRead, BufReader},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, ExitStatus, Stdio},
};

const SCRIPT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scripts/private-desktop.sh"
);

/// Runs this same program again, with the same arguments, where it can't reach
/// the user's clipboard. None if it is there already. The script ends with 2 if
/// this computer lacks what it needs, having said so.
pub fn run_in_private_desktop() -> Option<ExitStatus> {
    if in_private_desktop() {
        return None;
    }
    let me = std::env::current_exe().expect("this program has a path");
    let mut again = Command::new(SCRIPT);
    again.arg(me).args(std::env::args_os().skip(1));
    Some(again.status().expect("the script starts"))
}

/// The path of a socket, and short, as it has to fit in about 100 bytes.
pub fn name(process: u32, number: u64) -> String {
    let folder = std::env::var("XDG_RUNTIME_DIR").unwrap_or_default();
    format!("{folder}/c{process}-{number}/display")
}

/// A desktop with nothing on it. It ends when this is dropped.
pub struct PrivateClipboard {
    desktop: Child,
    folder: PathBuf,
    /// Closed when this process ends, however that happens.
    _alive: ChildStdin,
}

impl PrivateClipboard {
    pub fn new(_: &Path, name: &str) -> Self {
        assert!(
            in_private_desktop(),
            "this needs a clipboard, and must not find the user's. \
             Run it with scripts/private-desktop.sh"
        );
        let socket = Path::new(name);
        let folder = socket.parent().expect("a name of ours").to_path_buf();
        std::fs::create_dir(&folder).expect("nobody else uses it");
        let mut desktop = Command::new(SCRIPT);
        // Hyprland needs the graphics card. Otherwise it can stay out of this, as
        // nobody looks.
        if std::env::var_os("DESKTOP").is_none_or(|d| d != "hyprland") {
            desktop.env("WLR_RENDERER", "pixman");
        }
        let mut desktop = desktop
            .args(["sh", "-c", "echo \"display $WAYLAND_DISPLAY\"; exec cat"])
            .env("XDG_RUNTIME_DIR", &folder)
            .env("HOME", &folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // To end all of it at once.
            .process_group(0)
            .spawn()
            .expect("the script starts");
        let alive = desktop.stdin.take().expect("it is piped");
        let out = BufReader::new(desktop.stdout.take().expect("it is piped"));
        // Hyprland says a few things of its own first.
        let mut lines = out.lines().map_while(Result::ok);
        let display = lines.find_map(|l| Some(l.strip_prefix("display ")?.to_string()));
        let display = display.expect("the private desktop starts");
        std::os::unix::fs::symlink(display, socket).expect("the folder is ours");
        Self {
            desktop,
            folder,
            _alive: alive,
        }
    }
}

impl Drop for PrivateClipboard {
    fn drop(&mut self) {
        let group = rustix::process::Pid::from_child(&self.desktop);
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        let _ = self.desktop.wait();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}
