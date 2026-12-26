//! What a running process costs, as the system counts it.

#[cfg(target_os = "linux")]
use std::path::Path;
use std::{collections::HashMap, path::PathBuf};

/// Memory is in bytes, and what other processes use as well is left out.
pub struct Usage {
    pub footprint: u64,
    pub cpu_ns: u64,
    /// By thread on Linux, where the count of a thread goes when it ends.
    wakeups: HashMap<PathBuf, u64>,
}

impl Usage {
    pub fn wakeups_since(&self, before: &Self) -> u64 {
        let earlier = |thread| before.wakeups.get(thread).copied().unwrap_or(0);
        self.wakeups.iter().map(|(t, n)| n - earlier(t)).sum()
    }
}

#[cfg(target_os = "macos")]
pub fn usage(pid: i32) -> Usage {
    #[repr(C)]
    struct Timebase {
        numer: u32,
        denom: u32,
    }
    unsafe extern "C" {
        fn mach_timebase_info(info: *mut Timebase) -> libc::c_int;
    }
    let mut base = Timebase { numer: 0, denom: 0 };
    // SAFETY: both calls fill in a struct of the type they expect, and zeroes
    // are a valid value for it.
    let info = unsafe {
        mach_timebase_info(&mut base);
        let mut info: libc::rusage_info_v4 = std::mem::zeroed();
        let to = (&raw mut info).cast();
        assert_eq!(libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, to), 0);
        info
    };
    let ticks = info.ri_user_time + info.ri_system_time;
    Usage {
        footprint: info.ri_phys_footprint,
        cpu_ns: ticks * u64::from(base.numer) / u64::from(base.denom),
        wakeups: [(PathBuf::new(), info.ri_interrupt_wkups)].into(),
    }
}

#[cfg(target_os = "linux")]
pub fn usage(pid: i32) -> Usage {
    let process = Path::new("/proc").join(pid.to_string());
    let memory = std::fs::read_to_string(process.join("smaps_rollup")).expect("it is running");
    let threads = std::fs::read_dir(process.join("task")).expect("it is running");
    let threads = threads.map(|t| t.expect("it is running").path());
    Usage {
        footprint: (number(&memory, "Pss_Anon:") + number(&memory, "SwapPss:")) << 10,
        cpu_ns: cpu_ns(pid),
        wakeups: threads
            .filter_map(|t| {
                // It may have ended since.
                let status = std::fs::read_to_string(t.join("status")).ok()?;
                let count = number(&status, "voluntary_ctxt_switches:");
                Some((t, count))
            })
            .collect(),
    }
}

/// The number after this name, in a file with a line for each.
#[cfg(target_os = "linux")]
fn number(text: &str, name: &str) -> u64 {
    let line = text.lines().find_map(|l| l.strip_prefix(name));
    let number = line.and_then(|l| l.split_whitespace().next()?.parse().ok());
    number.unwrap_or_else(|| panic!("no {name}"))
}

/// Includes threads that have ended.
#[cfg(target_os = "linux")]
fn cpu_ns(pid: i32) -> u64 {
    // SAFETY: both calls only fill in the value they are given, and zeroes are
    // valid for it.
    let time = unsafe {
        let mut clock = 0;
        assert_eq!(libc::clock_getcpuclockid(pid, &mut clock), 0);
        let mut time: libc::timespec = std::mem::zeroed();
        assert_eq!(libc::clock_gettime(clock, &mut time), 0);
        time
    };
    time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64
}
