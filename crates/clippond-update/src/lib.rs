//! What the apps share about updates.
//!
//! Every release on GitHub comes with `update.json`, a small file that we sign. It
//! names the newest version and, for each system, a file with its size and hash.
//! This crate says when to look for it, checks it and what it leads to, and
//! remembers what the user wants. It opens no connection. The app fetches, and
//! hands over what came.
//!
//! It is apart from `clippond-core`, which talks to nothing but paired devices.

mod kept;
mod release;
mod schedule;
mod source;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod updates;
mod version;

pub use kept::{is_on_trial, is_settled, was_taken_out};
pub use release::{Build, Invalid, LIMIT, Release, SYSTEMS, Signed};
pub use source::{Source, is_for_a_test, page};
pub use updates::{Found, News, Offer, State, Updates};
pub use version::Version;
