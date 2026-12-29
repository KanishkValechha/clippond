//! The lock that gives one process the use of a profile folder.

use crate::{identity::Identity, store::Store};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// Held for as long as a profile is in use. The system lets go of it however
/// the process ends. Keep it until the process does, and take it before
/// starting the engine.
#[derive(Clone)]
pub struct ProfileLock {
    pub(super) dir: PathBuf,
    _file: Arc<File>,
}

impl ProfileLock {
    /// None if another process is using the profile. Makes the folder if it is
    /// missing, and refuses one that holds other things.
    ///
    /// The other process may be about to quit. A second launch should ask it
    /// to [`Request::Show`](super::Request::Show) itself, and come back here if there is no answer.
    pub fn take(dir: &Path) -> io::Result<Option<Self>> {
        refuse_other_folders(dir)?;
        Store::open(dir)?;
        let dir = dir.canonicalize()?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("lock"))?;
        // `is_running` holds it for an instant, so one refusal means little.
        for _ in 0..5 {
            match file.try_lock() {
                Ok(()) => {
                    return Ok(Some(Self {
                        dir,
                        _file: Arc::new(file),
                    }));
                }
                Err(fs::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
                Err(fs::TryLockError::Error(e)) => return Err(e),
            }
        }
        Ok(None)
    }
}

/// A profile folder is made private to the user. Doing that to somebody's home
/// or shared folder, given by mistake, could break other things.
fn refuse_other_folders(dir: &Path) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        r => r?,
    };
    // With a key of ours in it, it has been a profile before, whatever else
    // people have put there. Other programs have files with that name too.
    if fs::read(dir.join("device.key")).is_ok_and(|key| Identity::from_pkcs8(&key).is_ok()) {
        return Ok(());
    }
    let mut names = Vec::new();
    for e in entries {
        names.push(e?.file_name().to_string_lossy().into_owned());
    }
    names.retain(|n| n != ".DS_Store");
    // Without one, it is what a first run leaves if it ends early, or a profile
    // that has lost its key. We make the lock first and never write to it.
    let locked = || fs::metadata(dir.join("lock")).is_ok_and(|m| m.is_file() && m.len() == 0);
    if names.is_empty() || (names.iter().all(|n| is_ours(n)) && locked()) {
        return Ok(());
    }
    let why = "it holds other things. Choose a new or empty folder";
    Err(io::Error::new(io::ErrorKind::InvalidInput, why))
}

/// Do we ever make a file with this name in a profile?
fn is_ours(name: &str) -> bool {
    const KEPT: [&str; 8] = [
        "lock",
        "control.sock",
        "device.key",
        "devices.json",
        "settings.json",
        "last-clip.json",
        // The desktop app's: what it knows of new versions, and a download.
        "updates.json",
        "update",
    ];
    if KEPT.contains(&name) {
        return true;
    }
    // See `store`: a file that is being written, or was damaged.
    let Some((stem, extension)) = name.split_once('.') else {
        return false;
    };
    let number = extension.strip_prefix("tmp").unwrap_or_default();
    let being_written = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    ["device", "devices", "settings", "last-clip", "updates"].contains(&stem)
        && (being_written || extension == "damaged")
}

/// Whether some process is using this profile.
pub fn is_running(dir: &Path) -> bool {
    let Ok(file) = File::open(dir.join("lock")) else {
        return false;
    };
    matches!(file.try_lock_shared(), Err(fs::TryLockError::WouldBlock))
}
