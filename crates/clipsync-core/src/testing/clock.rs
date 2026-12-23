//! A clock that follows tokio's.

use crate::clock::Clock;
use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::time::Instant;

/// Follows tokio's clock, so pausing that one pauses this one.
pub struct TestClock {
    /// How wrong this device's idea of the time is.
    skew_ms: i64,
    slept_ms: AtomicU64,
}

impl TestClock {
    pub fn new(skew_ms: i64) -> Arc<Self> {
        Arc::new(Self {
            skew_ms,
            slept_ms: AtomicU64::new(0),
        })
    }
    /// The computer was asleep for a while. Timers did not run.
    pub fn slept(&self, d: Duration) {
        self.slept_ms.fetch_add(d.as_millis() as u64, Relaxed);
    }
}

impl Clock for TestClock {
    fn wall_ms(&self) -> u64 {
        (1_790_000_000_000 + self.boot_ms()).saturating_add_signed(self.skew_ms)
    }
    fn boot_ms(&self) -> u64 {
        // A paused clock stops when its test begins. If the disk was slow, that
        // was a while ago, so start well before it or this one would stand still
        // until the paused one had caught up.
        static START: OnceLock<std::time::Instant> = OnceLock::new();
        let start = *START.get_or_init(|| {
            let now = std::time::Instant::now();
            now.checked_sub(Duration::from_secs(60)).unwrap_or(now)
        });
        let awake = Instant::now().into_std().saturating_duration_since(start);
        1_000_000 + awake.as_millis() as u64 + self.slept_ms.load(Relaxed)
    }
}
