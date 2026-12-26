//! Every interval and limit that the engine and the devices go by.

use std::time::Duration;

/// Every interval and limit. See "Staying honest" in docs/DESIGN.md.
#[derive(Clone, Debug)]
pub struct Timings {
    /// An accepted connection must finish its handshake and greeting by then.
    pub handshake: Duration,
    /// The same for one we dial, including connecting.
    pub dial: Duration,
    /// Waits after the first, second and later failures. The last one repeats.
    pub retry: Vec<Duration>,
    /// How long after losing a device to start a fresh attempt every
    /// `eager_every`, beside those still waiting for an answer. Zero for never,
    /// which is also what happens on battery.
    pub eager_for: Duration,
    pub eager_every: Duration,
    pub spare_retry: Duration,
    /// Silence before asking for proof of life.
    pub ping_every: Duration,
    pub ping_every_on_battery: Duration,
    pub ping_timeout: Duration,
    /// The limit when a clip was just sent or the user is looking.
    pub send_timeout: Duration,
    /// An answer this late is worth telling the user about.
    pub overdue: Duration,
    /// An answer this late sends the clip again on another connection.
    pub hedge: Duration,
    /// How long a large transfer may make no progress.
    pub stall: Duration,
    /// How long after losing contact to say "Reconnecting".
    pub reconnecting: Duration,
    /// A connection that lasted this long was a working one.
    pub settled: Duration,
    /// How long a closing connection may take to say its last words.
    pub linger: Duration,
    /// How long after "Get last clip" its answer still counts.
    pub asked_for: Duration,
    /// How long to sleep before looking for the others again, in case nobody
    /// says that the computer woke up. None waits for `DidWake`, however often
    /// the system stops us and lets us go on.
    pub sleep_limit: Option<Duration>,
}

impl Default for Timings {
    fn default() -> Self {
        let ms = Duration::from_millis;
        Self {
            handshake: ms(5000),
            dial: ms(3000),
            retry: [250, 500, 1000, 2000, 5000, 10_000].map(ms).to_vec(),
            eager_for: ms(30_000),
            eager_every: ms(1000),
            spare_retry: ms(30_000),
            ping_every: ms(3000),
            ping_every_on_battery: ms(15_000),
            ping_timeout: ms(2000),
            send_timeout: ms(1500),
            overdue: ms(600),
            hedge: ms(300),
            stall: ms(5000),
            reconnecting: ms(20_000),
            settled: ms(5000),
            linger: ms(1000),
            asked_for: ms(60_000),
            sleep_limit: Some(ms(30_000)),
        }
    }
}

impl Timings {
    pub(crate) fn retry_after(&self, failures: u32) -> Duration {
        let at = (failures.max(1) as usize - 1).min(self.retry.len().saturating_sub(1));
        self.retry
            .get(at)
            .copied()
            .unwrap_or(Duration::from_secs(10))
    }
}
