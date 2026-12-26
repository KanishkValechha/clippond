//! Times the popup by itself, for `--measure`.
//!
//! A picture counts once the desktop has it. On the display it is up to one refresh
//! later.

use super::{
    icon::{MenuBarIcon, uptime},
    window::PopupWindow,
};
use gpui::{AsyncApp, Window};
use serde::Serialize;
use std::{
    fs,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// The last of the marks.
const SHOWN: &str = "shown";

static ON: AtomicBool = AtomicBool::new(false);
static MARKS: Mutex<Vec<(&str, f64)>> = Mutex::new(Vec::new());
/// Milliseconds from the start of the process to when a bar could show the icon.
static ICON_OFFERED: Mutex<f64> = Mutex::new(0.);

/// Notes that opening the popup has got this far.
pub fn mark(what: &'static str) {
    if ON.load(Ordering::Relaxed) {
        MARKS.lock().unwrap().push((what, uptime()));
    }
}

pub(super) fn mark_next_frame(window: &Window) {
    // This comes just before the picture is drawn and handed over, all in one go. So
    // whatever waits for its turn is next.
    window.on_next_frame(|window, cx| {
        let turn = window.spawn(cx, async |_| mark(SHOWN));
        turn.detach();
    });
}

pub(super) fn icon_offered() {
    *ICON_OFFERED.lock().unwrap() = since_start();
}

/// The kernel notes the start in hundredths of a second.
fn since_start() -> f64 {
    let stat = fs::read_to_string("/proc/self/stat").unwrap_or_default();
    // The second field is a name in brackets, which may contain anything.
    let fields = stat.rsplit_once(')').map_or("", |(_, rest)| rest);
    let ticks = fields
        .split_whitespace()
        .nth(19)
        .and_then(|t| t.parse().ok());
    (uptime() - ticks.unwrap_or(0.) / 100.) * 1e3
}

#[derive(Serialize)]
struct Report {
    icon_offered: f64,
    opened: Vec<Opened>,
    rests: Vec<Rest>,
}

#[derive(Serialize)]
struct Opened {
    /// From the press to the first picture, in milliseconds.
    first_frame: Option<f64>,
    /// What our own part of that took, from the press as well.
    marks: Vec<(&'static str, f64)>,
}

#[derive(Serialize)]
struct Rest {
    what: &'static str,
    seconds: f64,
    usage: Usage,
    cpu_percent: f64,
    wakeups_per_second: f64,
}

#[derive(Serialize, Clone, Copy, Default)]
struct Usage {
    /// What the system can't get back by dropping pages, which is what macOS counts.
    footprint_mb: f64,
    /// That, the program itself, and libraries that others use as well.
    resident_mb: f64,
    cpu_seconds: f64,
    wakeups: f64,
}

/// The number after this name, in a file with a line for each.
fn number(text: &str, name: &str) -> f64 {
    let line = text.lines().find_map(|l| l.strip_prefix(name));
    let number = line.and_then(|l| l.split_whitespace().next()?.parse().ok());
    number.unwrap_or(0.)
}

fn usage() -> Usage {
    let memory = fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
    let footprint = number(&memory, "Private_Dirty:") + number(&memory, "Swap:");
    // SAFETY: it fills in the structure it is given.
    let used = unsafe {
        let mut used: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut used);
        used
    };
    let seconds = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
    Usage {
        footprint_mb: footprint / 1024.,
        resident_mb: number(&memory, "Rss:") / 1024.,
        cpu_seconds: seconds(used.ru_utime) + seconds(used.ru_stime),
        // Includes threads that have ended.
        wakeups: used.ru_nvcsw as f64,
    }
}

async fn pause(ms: u64, cx: &AsyncApp) {
    cx.background_executor()
        .timer(Duration::from_millis(ms))
        .await;
}

async fn rest(what: &'static str, ms: u64, cx: &AsyncApp) -> Rest {
    let (began, before) = (uptime(), usage());
    pause(ms, cx).await;
    let (seconds, usage) = (uptime() - began, usage());
    Rest {
        what,
        seconds,
        cpu_percent: (usage.cpu_seconds - before.cpu_seconds) / seconds * 100.,
        wakeups_per_second: (usage.wakeups - before.wakeups) / seconds,
        usage,
    }
}

async fn open(icon: &MenuBarIcon, cx: &AsyncApp) -> Opened {
    MARKS.lock().unwrap().clear();
    let pressed = uptime();
    icon.press();
    let shown = || MARKS.lock().unwrap().iter().find(|m| m.0 == SHOWN).copied();
    while shown().is_none() && uptime() < pressed + 1.5 {
        pause(5, cx).await;
    }
    pause(200, cx).await;
    let since = |t: f64| (t - pressed) * 1e3;
    let marks = std::mem::take(&mut *MARKS.lock().unwrap()).into_iter();
    let marks: Vec<_> = marks.map(|(what, at)| (what, since(at))).collect();
    Opened {
        first_frame: marks.iter().find(|m| m.0 == SHOWN).map(|m| m.1),
        marks,
    }
}

pub async fn run(
    icon: &MenuBarIcon,
    _: &PopupWindow,
    (cycles, resting): (u32, Duration),
    file: &Path,
    cx: &AsyncApp,
) {
    ON.store(true, Ordering::Relaxed);
    let long = resting.as_millis() as u64;
    let mut report = Report {
        icon_offered: 0.,
        opened: Vec::new(),
        rests: Vec::new(),
    };
    pause(500, cx).await;
    for i in 0..cycles {
        // Most people open it after a long time of not doing so.
        if long > 0 {
            let what = if i == 0 { "before any popup" } else { "closed" };
            report.rests.push(rest(what, long, cx).await);
        }
        report.opened.push(open(icon, cx).await);
        if long > 0 && i + 1 == cycles {
            report.rests.push(rest("open", 4000, cx).await);
        }
        icon.press();
        pause(500, cx).await;
    }
    if long > 0 {
        let last = rest("closed", long.min(20_000), cx).await;
        report.rests.push(last);
    }
    report.icon_offered = *ICON_OFFERED.lock().unwrap();
    println!("{}", summary(&report.opened));
    let written = serde_json::to_vec_pretty(&report).map_err(std::io::Error::other);
    if let Err(e) = written.and_then(|json| fs::write(file, json)) {
        eprintln!("Can't write what was measured: {e}");
    }
}

fn summary(opened: &[Opened]) -> String {
    let mut times: Vec<_> = opened.iter().filter_map(|o| o.first_frame).collect();
    times.sort_by(f64::total_cmp);
    match times.as_slice() {
        [] => "The popup never appeared".into(),
        all => format!(
            "{} of {} times, median {:.0} ms, worst {:.0} ms",
            all.len(),
            opened.len(),
            all[all.len() / 2],
            all[all.len() - 1]
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_from_proc() {
        let text = "Rss:   2048 kB\nPss:  7 kB\n";
        assert_eq!(number(text, "Rss:"), 2048.);
        assert_eq!(number(text, "Swap:"), 0.);
        assert!(usage().resident_mb > 1. && since_start() > 0.);
        let opened = |first_frame| Opened {
            first_frame,
            marks: vec![],
        };
        let all = [opened(Some(20.)), opened(None), opened(Some(30.))];
        assert_eq!(summary(&all), "2 of 3 times, median 30 ms, worst 30 ms");
        assert_eq!(summary(&all[1..2]), "The popup never appeared");
    }
}
