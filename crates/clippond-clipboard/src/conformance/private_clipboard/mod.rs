//! Clipboards that nobody else uses, one for each test. On macOS the system
//! makes one for any name. On Linux each needs a desktop of its own.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "linux")]
pub use linux::run_in_private_desktop;
#[cfg(target_os = "linux")]
pub(super) use linux::{PrivateClipboard, name};
#[cfg(target_os = "macos")]
pub(super) use macos::{PrivateClipboard, name};

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// A name for a private clipboard that nobody else uses.
pub fn unique_name() -> String {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    name(std::process::id(), NUMBER.fetch_add(1, Relaxed))
}
