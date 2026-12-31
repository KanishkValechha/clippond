//! What only Linux has: the icon in the bar, the popup's place on a Wayland
//! desktop, and what the desktop says about looks, sleep and the battery. The rest
//! of the app knows it as `platform`, and `mac` offers the same names.

pub mod clipboard;
mod desktop;
mod firewall;
pub mod icon;
pub mod login;
pub mod look;
pub mod measure;
mod open;
mod picture;
pub mod power;
pub mod process;
mod sheet;
pub mod update;
pub mod window;

pub use open::{application, open};

/// What other devices are told this one is.
pub const NAME: &str = "Linux";
/// Of the desktop entry, the icon and the popup's layer.
const APP_ID: &str = "app.clippond";
