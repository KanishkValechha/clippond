//! The shared suite against every backend, and what only one of them has to get
//! right. It never touches the real clipboard: each test has a private one,
//! which it removes again.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

use clippond_clipboard::conformance::{self, FakeRig};

#[test]
fn fake() {
    conformance::run(&|access| Box::new(FakeRig::new(access)));
}
