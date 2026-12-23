//! The user, the screen and the system that a helper under test believes in.

use crate::*;

/// What `clipsync-other-app`, when it stands in for the helper, takes for the
/// user, the screen and the rest of the system. It reads this from
/// [`World::file`] whenever it wants to know. Times are by the clock that the
/// helper uses, and None is right now.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct World {
    pub access: Access,
    pub away: bool,
    pub moved: Option<Duration>,
    pub pressed: Option<Duration>,
    pub clicked: Option<Duration>,
    pub command_held: bool,
    pub button_held: bool,
    /// A notification to act on, once for each number.
    pub post: (u64, String),
    /// Somebody else copies in the middle of our next write.
    pub steal: Option<Steal>,
    /// So many times the system has no data at hand, though it lists the format.
    pub nothing_at_first: u32,
    /// The helper dies once it has written, before it can say so.
    pub die_after_write: bool,
    /// How long the helper takes to start.
    pub slow_start_ms: u64,
    /// The helper dies this long after it started.
    pub die_after_ms: Option<u64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum Steal {
    BeforeClearing,
    BeforeWriting,
    /// The same, but the change number moves only 5 ms later.
    BeforeWritingUnseen,
}

impl Default for World {
    /// Somebody is there, and busy with something else.
    fn default() -> Self {
        Self {
            access: Access::Allowed,
            away: false,
            moved: None,
            pressed: Some(Duration::ZERO),
            clicked: Some(Duration::ZERO),
            command_held: false,
            button_held: false,
            post: (0, String::new()),
            steal: None,
            nothing_at_first: 0,
            die_after_write: false,
            slow_start_ms: 0,
            die_after_ms: None,
        }
    }
}

impl World {
    pub fn file(pasteboard: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("{pasteboard}.world"))
    }
    /// The helper writes down here how each clip was put on the clipboard.
    pub fn writes(pasteboard: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("{pasteboard}.writes"))
    }
    pub fn of(pasteboard: &str) -> Self {
        let text = std::fs::read(Self::file(pasteboard)).unwrap_or_default();
        serde_json::from_slice(&text).unwrap_or_default()
    }
    pub fn save(&self, pasteboard: &str) {
        // Whole or not at all, because the helper may be reading.
        let (to, new) = (
            Self::file(pasteboard),
            Self::file(pasteboard).with_extension("new"),
        );
        std::fs::write(&new, serde_json::to_vec(self).unwrap()).unwrap();
        std::fs::rename(new, to).unwrap();
    }
    pub fn forget(pasteboard: &str) {
        let _ = std::fs::remove_file(Self::file(pasteboard));
        let _ = std::fs::remove_file(Self::writes(pasteboard));
    }
}
