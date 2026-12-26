//! Starts the clipboard that people copy to, or a private one for a test.

use crate::options::{ClipboardChoice, Options};
use clippond_clipboard::linux::{self, Display, LinuxClipboard};
use std::io;

/// None for a pretend one, which needs nothing from the desktop.
pub fn start(o: &Options) -> io::Result<Option<LinuxClipboard>> {
    let display = match &o.clipboard {
        ClipboardChoice::Fake => return Ok(None),
        ClipboardChoice::Private(socket) => Display::Private(socket.into()),
        ClipboardChoice::Real => Display::User,
    };
    LinuxClipboard::start(linux::Options { display }).map(Some)
}
