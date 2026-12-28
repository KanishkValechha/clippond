//! Real `clippond` processes, and what they say about themselves. Everything
//! started here ends with this program, however that happens.

mod command_line;
mod daemon;
mod dice;
mod process;
mod programs;
mod proxy;
mod story;
mod usage;

pub use command_line::{Pairing, Running, cli};
pub use daemon::{Copied, Daemon, Setup, meet, pair};
pub use dice::Dice;
pub use process::{Process, folder, free_port, leftovers};
pub use programs::*;
pub use proxy::Proxy;
pub use story::Story;
pub use usage::usage;

use clippond_core::clock::trace_ns;
use std::time::Duration;

pub type ClipId = clippond_clipboard::ClipId;

pub fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}
pub fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// Milliseconds between two moments.
pub fn between(from: u64, to: u64) -> f64 {
    to.saturating_sub(from) as f64 / 1e6
}
pub fn now() -> u64 {
    trace_ns()
}
