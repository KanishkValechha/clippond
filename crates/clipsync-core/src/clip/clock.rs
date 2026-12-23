//! The clock that all the devices share.

use super::{
    SyncState,
    meta::{MAX_COUNTER, Stamp, Told},
};

pub(super) const YEAR_MS: u64 = 365 * 24 * 3600 * 1000;

/// How far another device can move our clock at once. Clocks that are merely
/// wrong differ by less, even one that has lost its battery.
pub(super) const LEAP_MS: u64 = 100 * YEAR_MS;

/// It can do that again after this long. So a device that makes up the time
/// needs most of a year to reach the end of the numbers, where nothing could
/// beat its clip. And devices that it took to different places soon meet again.
/// If each refused what is too late by its own clock, they would not.
pub(super) const LEAP_EVERY_MS: u64 = 5000;

/// Clocks differ by about as long as messages take. Only more than this shows
/// that ours was wrong.
pub(super) const CLOSE_MS: u64 = 100;

/// A message can be stuck for this long before its connection is given up. So
/// this much may be missing from the age of a clip that came by one, and from
/// what we believe about the clock.
const STUCK_MS: u64 = 5000;

impl SyncState {
    /// The time to tell other devices, so that their next copy beats every
    /// stamp seen here. Only milliseconds travel, so a counter rounds up.
    pub fn clock_ms(&self, now: u64) -> u64 {
        let past_last = self
            .last
            .ms
            .saturating_add(u64::from(self.last.counter > 0));
        now.saturating_add(self.ahead).max(past_last)
    }

    /// Another device told us the time, or our own clock did. True if ours was
    /// so slow that the current clip got a new stamp.
    pub fn observe(&mut self, ms: u64, now: u64, wall: u64) -> bool {
        if now.saturating_sub(self.settled.0) >= LEAP_EVERY_MS {
            self.settled = (now, self.ahead);
        }
        let from = now.saturating_add(self.settled.1).max(wall);
        let ahead = ms.min(from.saturating_add(LEAP_MS)).saturating_sub(now);
        self.ahead = self.ahead.max(ahead);
        let Some(cur) = &mut self.current else {
            return false;
        };
        let Some(copied_at) = cur.copied_at else {
            return false;
        };
        // All of it since then, or small steps would add up unseen.
        let slow_by = self.ahead - cur.ahead;
        let mut stamp = Stamp {
            ms: copied_at.saturating_add(self.ahead),
            counter: 0,
        };
        if !cur.made_here {
            // Its own device does this better, if it is still around.
            stamp.ms = stamp.ms.min(cur.stamp.ms + slow_by);
        }
        let close = if cur.made_here { CLOSE_MS } else { STUCK_MS };
        if slow_by <= close || stamp <= cur.stamp {
            return false;
        }
        cur.stamp_anew(stamp, self.ahead);
        self.last = self.last.max(stamp);
        true
    }

    /// A stamp from elsewhere, after `observe` was told its time. If that was too
    /// far to follow, the clip counts as copied just now until we get there.
    pub fn believed(&self, stamp: Stamp, now: u64) -> Stamp {
        stamp.min(Stamp {
            ms: now.saturating_add(self.ahead),
            counter: MAX_COUNTER,
        })
    }

    /// Another device said what it holds.
    pub fn heard(&mut self, t: &Told, now: u64) {
        self.last = self.last.max(t.stamp);
        if let Some(cur) = self
            .current
            .as_mut()
            .filter(|c| c.id == t.id && t.stamp > c.stamp)
        {
            cur.stamp_anew(t.stamp, self.ahead);
            // We started after it was copied, and learn only now when that was.
            cur.copied_at = cur.copied_at.or(Some(now.saturating_sub(t.age_ms)));
        }
    }
}
