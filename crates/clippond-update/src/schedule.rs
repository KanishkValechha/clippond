//! When to look for an update.

/// All times here are in milliseconds.
const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;

/// Once a day, but not everyone at the same time of day.
const EARLIEST: u64 = 20 * HOUR;
const LATEST: u64 = 28 * HOUR;
/// When GitHub wasn't reached at all, so it wasn't asked either.
const OFFLINE: u64 = HOUR;
/// After a start there is more important work first.
const AFTER_START: (u64, u64) = (MINUTE, 10 * MINUTE);

/// `chance` is a random number, here and below.
pub(crate) fn after_answer(now: u64, chance: u32) -> u64 {
    now + between(EARLIEST, LATEST, chance)
}

pub(crate) fn after_silence(now: u64) -> u64 {
    now + OFFLINE
}

pub(crate) fn after_start(now: u64, chance: u32) -> u64 {
    now + between(AFTER_START.0, AFTER_START.1, chance)
}

/// `next` was noted some time ago. If it is further away than it can be, the clock
/// was wrong at the time, and nobody should wait for years.
pub(crate) fn is_due(next: u64, now: u64) -> bool {
    now >= next || next - now > LATEST
}

fn between(from: u64, to: u64, chance: u32) -> u64 {
    from + (to - from) * u64::from(chance) / u64::from(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000_000;

    #[test]
    fn once_a_day_and_spread_out() {
        assert_eq!(after_answer(NOW, 0), NOW + 20 * HOUR);
        assert_eq!(after_answer(NOW, u32::MAX), NOW + 28 * HOUR);
        assert_eq!(after_start(NOW, 0), NOW + MINUTE);
        assert_eq!(after_start(NOW, u32::MAX), NOW + 10 * MINUTE);
    }

    #[test]
    fn a_wrong_clock_does_not_stop_it() {
        assert!(!is_due(NOW + 1, NOW));
        assert!(is_due(NOW, NOW));
        assert!(!is_due(NOW + LATEST, NOW));
        assert!(is_due(NOW + LATEST + 1, NOW));
    }
}
