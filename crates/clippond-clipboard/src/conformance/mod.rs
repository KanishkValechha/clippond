//! Behaviour every clipboard backend must share, and the pretend "other app"
//! that makes life hard for them.

mod fake_rig;
mod other_app;
mod private_clipboard;
mod suite;
mod world;

/// What this system calls the formats.
#[cfg(target_os = "linux")]
pub use crate::linux::names;
#[cfg(target_os = "macos")]
pub use crate::macos::names;
pub use fake_rig::FakeRig;
pub use other_app::{Act, Content, Did, OtherApp, fingerprint, hear, noise};
#[cfg(target_os = "linux")]
pub use private_clipboard::run_in_private_desktop;
pub use private_clipboard::unique_name;
pub use suite::run;
pub use world::{Steal, World};

use crate::*;

/// A backend, with a way to do things to its clipboard behind its back.
pub trait Rig {
    fn clipboard(&self) -> &dyn Clipboard;
    /// Another app copies this, and is slow between clearing and writing.
    fn copy_after(&mut self, gap: Duration, data: &ClipData, flags: Flags);
    fn copy(&mut self, data: &ClipData) {
        self.copy_after(Duration::ZERO, data, Flags::default());
    }
    /// Another app offers text and takes this long to hand it over, if it ever
    /// does.
    fn promise(&mut self, after: Option<Duration>);
    /// Another app offers text and dies.
    fn promise_and_die(&mut self);
    /// Another app writes the next clip of ours back in capitals.
    fn rewrite_next(&mut self, write: &mut dyn FnMut(&dyn Clipboard));
    /// What a paste would give.
    fn contents(&mut self) -> Vec<(Format, u64)>;
    fn set_access(&mut self, access: Access);

    /// The markers that apps can put on a clip here.
    fn markers(&self) -> Flags {
        Flags {
            concealed: true,
            transient: true,
            auto_generated: true,
            apple_remote: true,
        }
    }
    /// Whether the system can keep us from reading.
    fn has_restrictions(&self) -> bool {
        true
    }
    /// Whether the names of a clip stay when the app that offered it dies.
    /// Otherwise the clipboard is empty then.
    fn names_outlive_their_app(&self) -> bool {
        true
    }
}

/// Makes a rig where reading is restricted like this from the start.
pub type NewRig<'a> = &'a dyn Fn(Access) -> Box<dyn Rig>;

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}
