//! How the command line and a second launch talk to the running app: a Unix
//! socket in the profile folder that carries JSON, one message per line. A
//! request gets one reply, except the two that go on streaming.
//!
//! Clip content never travels here, apart from the pretend clipboard's, which
//! exists only when the daemon runs with `--fake-clipboard`.

mod client;
mod fake;
mod messages;
mod pairing_window;
mod profile;
mod server;
mod socket;
#[cfg(test)]
mod tests;

pub use client::Client;
pub use messages::{About, Contents, Fake, Reply, Request};
pub use pairing_window::{PairingWindow, WindowHold};
pub use profile::{ProfileLock, is_running};
pub use server::{App, Server, serve};

use std::time::Duration;

/// How long a running app may take to answer a client.
const ANSWER_LIMIT: Duration = Duration::from_secs(5);
