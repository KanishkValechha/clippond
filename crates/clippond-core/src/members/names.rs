//! Names that people can tell apart.

use std::collections::BTreeSet;

/// What makes two names look the same.
pub(super) fn looks(name: &str) -> String {
    name.to_lowercase().split_whitespace().collect()
}

/// Names on one list, where no two may look the same.
#[derive(Default)]
pub struct Names(pub(super) BTreeSet<String>);

impl Names {
    /// Which copy of this name another one would be.
    pub(super) fn copy_of(&self, name: &str) -> u32 {
        if !self.0.contains(&looks(name)) {
            return 0;
        }
        (2..)
            .find(|n| !self.0.contains(&looks(&numbered(name, *n))))
            .expect("few devices")
    }
    /// Returns how to show it.
    pub fn add(&mut self, name: &str) -> String {
        let shown = numbered(name, self.copy_of(name));
        self.0.insert(looks(&shown));
        shown
    }
}

pub(super) fn numbered(name: &str, copy: u32) -> String {
    match copy {
        0 => name.into(),
        n => format!("{name} ({n})"),
    }
}
