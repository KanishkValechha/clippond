//! What is remembered in `updates.json` in the profile folder.

use crate::version::Version;
use serde::{Deserialize, Serialize};
use std::{fs, io, io::Write, os::unix::fs::OpenOptionsExt, path::Path};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Kept {
    /// Whether we may ask GitHub.
    pub allowed: bool,
    /// Updates install without anyone pressing a button.
    pub by_itself: bool,
    /// The signed file of the newest release seen, as it came. Its signature is checked again
    /// whenever it is read, so this file can't be used to slip us another.
    pub newest: Option<String>,
    /// Not offered until somebody looks for it.
    pub skipped: Option<Version>,
    /// It was skipped or failed before. It is offered, but doesn't install by itself.
    pub by_hand: Option<Version>,
    /// When the server last gave a good answer.
    pub checked_ms: Option<u64>,
    pub next_ms: u64,
    /// The version that ran last.
    pub ran: Option<Version>,
    /// The one that was about to take its place.
    pub installing: Option<Version>,
    /// It was put in place, didn't start, and was taken out again.
    pub failed: Option<Version>,
}

impl Default for Kept {
    /// An app that nobody looks after should still get its repairs. Whoever doesn't
    /// want that can switch both off.
    fn default() -> Self {
        Self {
            allowed: true,
            by_itself: true,
            newest: None,
            skipped: None,
            by_hand: None,
            checked_ms: None,
            next_ms: 0,
            ran: None,
            installing: None,
            failed: None,
        }
    }
}

impl Kept {
    /// A missing or damaged file counts as that of a new user.
    pub(crate) fn load(file: &Path) -> Self {
        let bytes = fs::read(file).unwrap_or_default();
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    /// Writes all of it or nothing.
    pub(crate) fn save(&self, file: &Path) -> io::Result<()> {
        let new = file.with_extension(format!("tmp{}", std::process::id()));
        let _ = fs::remove_file(&new);
        let mut options = fs::OpenOptions::new();
        let mut f = options
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&new)?;
        f.write_all(&serde_json::to_vec_pretty(self)?)?;
        f.sync_all()?;
        fs::rename(&new, file)
    }
}

/// For the program that put a new version in place: whether that one runs well.
/// It has said so with [`crate::Updates::runs_well`].
pub fn is_settled(file: &Path) -> bool {
    Kept::load(file).installing.is_none()
}

/// Whether this very version was put in place just now and has yet to show that it runs.
/// The one before it may find the same note, if it never came to that.
pub fn is_on_trial(file: &Path, version: Version) -> bool {
    Kept::load(file).installing == Some(version)
}

/// The new version was taken out again. The old one learns of it when it starts.
pub fn was_taken_out(file: &Path) {
    let mut kept = Kept::load(file);
    kept.failed = kept.installing.take();
    // The old version starts either way. It would only offer the update again.
    let _ = kept.save(file);
}
