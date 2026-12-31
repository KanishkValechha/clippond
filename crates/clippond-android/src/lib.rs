//! What the Android app sees of the engine. Kotlin does everything that needs
//! Android, and this crate turns it into what `clippond-core` expects.

mod clipboard;
mod engine;
mod link;
mod net;
#[cfg(test)]
mod tests;
mod updates;
mod view;

pub use clipboard::{ClipContent, ClipboardError, Copied, SystemClipboard};
pub use engine::{Clippond, Observer, SendOutcome, Setup, StartError, Way};
pub use link::{LinkAddress, Reach, link_addresses};
pub use updates::{
    UpdateError, UpdateFound, UpdateOffer, UpdateState, Updates, open_updates, page_of,
    update_limit,
};
pub use view::{LastClip, View};

uniffi::setup_scaffolding!();
