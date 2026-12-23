//! The macOS backend, in two halves that talk over pipes.
//!
//! `app` runs inside the program. It starts the helper, asks it for things and
//! replaces it when it hangs or dies. `helper` runs in a process of its own and
//! does all the pasteboard work. `wire` is what they say to each other.

mod app;
pub mod helper;
pub mod names;
mod wire;

pub use app::MacClipboard;
pub use helper::{alarm, image, pace};

use std::{io, path::PathBuf, process::Command, time::Duration};

/// The page in System Settings where the user decides which apps may read the
/// pasteboard. An app is listed there after [`MacClipboard::ask_for_access`].
pub const PRIVACY_SETTINGS: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Pasteboard";

const HELPER: &str = "clipsync-clipboard-helper";

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Pasteboard {
    /// The one the user copies to.
    General,
    /// A private one, for tests.
    Named(String),
}

#[derive(Clone, Debug)]
pub struct Options {
    pub helper: PathBuf,
    pub pasteboard: Pasteboard,
    /// Look this often, whatever the user does, and take every copy for one made
    /// by hand. Only for private pasteboards, where other programs play the user.
    pub every: Option<Duration>,
}

impl Options {
    /// With the helper that lies beside this program.
    pub fn new(pasteboard: Pasteboard) -> io::Result<Self> {
        let helper = std::env::current_exe()?
            .canonicalize()?
            .with_file_name(HELPER);
        Ok(Self {
            helper,
            pasteboard,
            every: None,
        })
    }

    fn command(&self) -> Command {
        let mut c = Command::new(&self.helper);
        match &self.pasteboard {
            Pasteboard::General => c.arg("--general"),
            Pasteboard::Named(name) => c.arg("--pasteboard").arg(name),
        };
        c
    }
}

/// Time since the computer started, sleep included. For how old something is.
/// The helper has the same.
pub fn now() -> Duration {
    clock(libc::CLOCK_MONOTONIC_RAW)
}

/// The same without sleep. For how long something may take, because nobody can
/// answer while the computer sleeps.
fn awake() -> Duration {
    clock(libc::CLOCK_UPTIME_RAW)
}

fn clock(which: libc::clockid_t) -> Duration {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `t` is a valid timespec for the call to fill in.
    unsafe { libc::clock_gettime(which, &mut t) };
    Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}
