//! Private pasteboards.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

pub fn name(process: u32, number: u64) -> String {
    format!("clippond-test-{process}-{number}")
}

/// Removes the pasteboard when it is dropped.
pub struct PrivateClipboard {
    app: PathBuf,
    name: String,
}

impl PrivateClipboard {
    /// The system makes it when it is first used.
    pub fn new(app: &Path, name: &str) -> Self {
        Self {
            app: app.into(),
            name: name.into(),
        }
    }
}

impl Drop for PrivateClipboard {
    fn drop(&mut self) {
        let _ = Command::new(&self.app)
            .args(["--release", &self.name])
            .status();
    }
}
