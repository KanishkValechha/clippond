//! The one way out, for everyone who asks: the popup, the menu, macOS, a signal
//! or the control socket.
//!
//! [`begin`] starts a clock that ends the process whatever happens. Before that
//! the engine says goodbye to the other devices and saves.

use std::{
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Everything has to be over by then.
const LIMIT: Duration = Duration::from_millis(950);
/// The longest that the engine may take. It leaves time to clean up after it.
pub const GOODBYE: Duration = Duration::from_millis(800);
/// Longer than this and we want to know why.
const SLOW: Duration = Duration::from_millis(400);

struct Leaving {
    asked_by: &'static str,
    began: Instant,
    steps: Vec<(&'static str, Duration)>,
}

static LEAVING: Mutex<Option<Leaving>> = Mutex::new(None);
#[cfg(target_os = "linux")]
static THEN: Mutex<Option<Box<dyn FnOnce() + Send>>> = Mutex::new(None);

fn leaving() -> MutexGuard<'static, Option<Leaving>> {
    LEAVING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Only the first one counts.
pub fn begin(asked_by: &'static str) {
    let mut now = leaving();
    if now.is_some() {
        return;
    }
    *now = Some(Leaving {
        asked_by,
        began: Instant::now(),
        steps: Vec::new(),
    });
    drop(now);
    std::thread::spawn(|| {
        std::thread::sleep(LIMIT);
        step("giving up");
        finish();
    });
}

/// Notes that this much is done.
pub fn step(what: &'static str) {
    if let Some(l) = &mut *leaving() {
        l.steps.push((what, l.began.elapsed()));
    }
}

/// Has this done right before the process ends. It is the way to another version. On
/// macOS that is up to a process of its own.
#[cfg(target_os = "linux")]
pub fn then(last: impl FnOnce() + Send + 'static) {
    *THEN.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(last));
}

/// Ends the process at once, without the destructors that AppKit and GPUI would
/// run. By now everything worth keeping is saved.
pub fn finish() -> ! {
    let leaving = leaving();
    if let Some(l) = &*leaving
        && l.began.elapsed() > SLOW
    {
        eprintln!("{}", report(l));
    }
    #[cfg(target_os = "linux")]
    if let Some(last) = THEN.lock().unwrap_or_else(PoisonError::into_inner).take() {
        last();
    }
    // It stays locked, so that nobody else reports the same.
    // SAFETY: ends the process and nothing else.
    unsafe { libc::_exit(0) }
}

fn report(l: &Leaving) -> String {
    let steps = l.steps.iter();
    let steps: Vec<_> = steps
        .map(|(what, at)| format!("{what} after {} ms", at.as_millis()))
        .collect();
    format!(
        "Quitting was slow, asked for by {}: {}.",
        l.asked_by,
        steps.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_one_says_where_the_time_went() {
        assert!(GOODBYE < LIMIT && LIMIT < Duration::from_secs(1));
        let l = Leaving {
            asked_by: "a signal",
            began: Instant::now(),
            steps: vec![
                ("goodbye", Duration::from_millis(500)),
                ("giving up", Duration::from_millis(950)),
            ],
        };
        assert_eq!(
            report(&l),
            "Quitting was slow, asked for by a signal: goodbye after 500 ms, \
             giving up after 950 ms."
        );
    }

    /// Runs as a process of its own, for the test below. Nobody ever finishes.
    #[test]
    #[ignore = "one half of another test"]
    fn hangs_while_quitting() {
        begin("a test");
        std::thread::sleep(Duration::from_secs(20));
    }

    #[test]
    fn the_limit_ends_a_process_that_hangs() {
        let start = Instant::now();
        let name = "quitting::tests::hangs_while_quitting";
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([name, "--exact", "--ignored", "--nocapture"])
            .output()
            .unwrap();
        let took = start.elapsed();
        assert!(out.status.success());
        assert!(
            took >= LIMIT && took < Duration::from_millis(1500),
            "{took:?}"
        );
        let said = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(
            said.contains("asked for by a test: giving up after"),
            "{said}"
        );
    }
}
