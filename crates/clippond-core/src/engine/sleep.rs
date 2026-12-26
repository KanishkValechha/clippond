//! Going to sleep, waking up, and noticing that we slept without being told.

use super::Core;
use crate::{connection::Connection, lock, wire::Leaving};
use std::{
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Duration,
};
use tokio::time::{Instant, sleep};

/// Not running for this long means that what waits to be read may be old.
const STOPPED_MS: u64 = 5000;

pub(super) struct Running {
    /// When we last knew that we were, by the boot clock.
    pub(super) at: u64,
    /// How often we were not, since the start.
    pub(super) suspensions: u64,
}

impl Core {
    /// How often we have not been running for a while, whether the whole
    /// computer slept or only this process was stopped. Whatever began before
    /// the latest of those may be as old as that, so nobody reads it any more.
    ///
    /// Counted under a lock. Many threads go on at once, and the first to look
    /// must not hide the gap from the rest.
    pub fn suspensions(&self) -> u64 {
        let mut r = lock(&self.running);
        let now = self.clock.boot_ms();
        let stopped = now.saturating_sub(r.at) > STOPPED_MS;
        r.at = r.at.max(now);
        let suspensions = r.suspensions + u64::from(stopped);
        r.suspensions = suspensions;
        drop(r);
        if stopped {
            self.reconnect_all();
        }
        suspensions
    }

    /// Says that we are going to sleep, and gives the connections that end now.
    pub(super) fn fall_asleep(&self) -> Vec<Arc<Connection>> {
        self.asleep.store(true, Relaxed);
        let all = self.all_peers();
        let connections = all
            .iter()
            .flat_map(|p| p.say_goodbye(self, Leaving::Sleeping, None))
            .collect();
        self.dirty.notify_one();
        connections
    }

    pub(super) fn woke(&self) {
        lock(&self.running).suspensions += 1;
        self.reconnect_all();
    }

    /// Makes every connection anew.
    fn reconnect_all(&self) {
        self.asleep.store(false, Relaxed);
        self.find_addrs();
        self.discovery.rescan.notify_one();
        for p in self.all_peers() {
            p.drop_connections();
            p.retry_now(self, true, None);
        }
    }
}

/// Notices sleep that the system did not announce, by comparing a clock that
/// stops during sleep with one that does not.
pub(super) async fn sleep_loop(core: Arc<Core>) {
    const EVERY: Duration = Duration::from_secs(2);
    let mut asleep_for = Duration::ZERO;
    loop {
        let (boot, awake) = (core.clock.boot_ms(), Instant::now());
        sleep(EVERY).await;
        let slept = core.clock.boot_ms().saturating_sub(boot) as u128;
        asleep_for = if core.is_asleep() {
            asleep_for + EVERY
        } else {
            Duration::ZERO
        };
        // The computer may also say it will sleep and then not do it.
        // Before that, `pulse_loop` or the first message to arrive notices.
        if slept > awake.elapsed().as_millis() + 3000 || asleep_for > Duration::from_secs(30) {
            asleep_for = Duration::ZERO;
            core.woke();
        }
    }
}

/// Shows that we are running, so that a gap can be told from silence.
pub(super) async fn pulse_loop(core: Arc<Core>) {
    loop {
        sleep(Duration::from_millis(STOPPED_MS / 5)).await;
        core.suspensions();
    }
}
