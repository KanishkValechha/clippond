//! Clip Sync's engine. No UI code, and nothing here depends on the platform's
//! windowing or clipboard. See docs/DESIGN.md for how the parts fit together.

pub mod api;
mod caller_limits;
pub mod clip;
pub mod clock;
mod connection;
#[cfg(unix)]
pub mod control;
mod discovery;
pub mod engine;
pub mod identity;
mod latch;
pub mod members;
pub mod net;
pub mod pairing;
mod peer;
pub mod store;
#[cfg(feature = "testing")]
pub mod testing;
pub mod tls;
pub mod wire;

/// A panic elsewhere must not take every later user of the lock down with it.
fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
