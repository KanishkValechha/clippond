//! Starts the clipboard that people copy to, or a private one for a test.

use crate::options::{ClipboardChoice, Options};
use clippond_clipboard::macos::{self, MacClipboard, Pasteboard};
use std::io;

/// None for a pretend one, which needs nothing from macOS.
pub fn start(o: &Options) -> io::Result<Option<MacClipboard>> {
    let pasteboard = match &o.clipboard {
        ClipboardChoice::Fake => return Ok(None),
        ClipboardChoice::Private(name) => Pasteboard::Named(name.clone()),
        ClipboardChoice::Real => Pasteboard::General,
    };
    let options = macos::Options {
        every: o.clipboard_every,
        ..macos::Options::new(pasteboard)?
    };
    MacClipboard::start(options).map(Some)
}
