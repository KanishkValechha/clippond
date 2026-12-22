//! Time, in two flavours. `wall_ms` may be wrong or jump. `boot_ms` only moves
//! forward and keeps running while the computer sleeps, so it measures age.

pub trait Clock: Send + Sync {
    fn wall_ms(&self) -> u64;
    fn boot_ms(&self) -> u64;
}

pub struct SystemClock {
    /// Test profiles can pretend their clock is wrong.
    pub skew_ms: i64,
}

impl Clock for SystemClock {
    fn wall_ms(&self) -> u64 {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        now.saturating_add(self.skew_ms).max(0) as u64
    }

    fn boot_ms(&self) -> u64 {
        // Rust's `Instant` stops during sleep on macOS, so ask the system.
        #[cfg(target_os = "macos")]
        const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC;
        #[cfg(any(target_os = "linux", target_os = "android"))]
        const CLOCK: libc::clockid_t = libc::CLOCK_BOOTTIME;
        #[cfg(unix)]
        {
            let mut t = libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            // SAFETY: `t` is a valid timespec for the call to fill in.
            unsafe { libc::clock_gettime(CLOCK, &mut t) };
            t.tv_sec as u64 * 1000 + t.tv_nsec as u64 / 1_000_000
        }
        #[cfg(not(unix))]
        {
            use std::sync::OnceLock;
            static START: OnceLock<std::time::Instant> = OnceLock::new();
            START
                .get_or_init(std::time::Instant::now)
                .elapsed()
                .as_millis() as u64
        }
    }
}

/// Nanoseconds on a clock every process on this machine shares. Only for
/// measuring speed between local instances.
pub fn trace_ns() -> u64 {
    #[cfg(target_os = "macos")]
    const CLOCK: libc::clockid_t = libc::CLOCK_UPTIME_RAW;
    #[cfg(all(unix, not(target_os = "macos")))]
    const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC;
    #[cfg(unix)]
    {
        let mut t = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: as above.
        unsafe { libc::clock_gettime(CLOCK, &mut t) };
        t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
    }
    #[cfg(not(unix))]
    {
        0
    }
}
