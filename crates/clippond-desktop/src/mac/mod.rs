//! What only macOS has: the menu bar icon, the panel around the popup, and the
//! system's colours. The rest of the app knows it as `platform`, and `linux` offers
//! the same names.

mod by_accessibility;
pub mod clipboard;
mod colours;
mod fade;
pub mod icon;
pub mod login;
pub mod measure;
mod notifications;
mod open;
mod panel;
pub mod power;
pub mod process;
mod screen_reader;
pub mod update;
pub mod window;

pub use open::{application, open};

/// What other devices are told this one is.
pub const NAME: &str = "macOS";
