//! Times the popup by itself, for `--measure`.
//!
//! A frame counts when the display showed it. Metal tells for each drawable
//! when that was, on the clock that `CACurrentMediaTime` and AppKit's events
//! use too. For that the popup's layer gets a subclass that asks every drawable
//! to report.

use super::{
    fade::FADE_MS,
    icon::{MenuBarIcon, uptime},
    panel::Panel,
    window::PopupWindow,
};
use block2::RcBlock;
use gpui::AsyncApp;
use objc2::{
    ClassType, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
};
use objc2_metal::MTLDrawable;
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};
use serde::Serialize;
use std::{
    path::Path,
    ptr::NonNull,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, SystemTime},
};

static ON: AtomicBool = AtomicBool::new(false);
static PRESENTED: Mutex<Vec<f64>> = Mutex::new(Vec::new());
/// Pictures of which Metal never says when they were shown.
static UNTIMED: AtomicU32 = AtomicU32::new(0);
static MARKS: Mutex<Vec<(&str, f64)>> = Mutex::new(Vec::new());
/// In milliseconds since the start of the process.
static STARTED: Mutex<Started> = Mutex::new(Started {
    icon_made: 0.,
    icon_visible: 0.,
});

#[derive(Clone, Copy, Serialize)]
struct Started {
    icon_made: f64,
    icon_visible: f64,
}

/// Then every step of the fade draws a picture, so that a late one shows.
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

define_class!(
    // SAFETY: it adds no storage, so that an existing layer can become one, and
    // calls the original.
    #[unsafe(super(CAMetalLayer))]
    struct TimedLayer;

    impl TimedLayer {
        #[unsafe(method_id(nextDrawable))]
        fn next_drawable(&self) -> Option<Retained<ProtocolObject<dyn CAMetalDrawable>>> {
            // SAFETY: the same signature as here.
            let d: Option<Retained<ProtocolObject<dyn CAMetalDrawable>>> =
                unsafe { msg_send![super(self), nextDrawable] };
            if let Some(d) = &d {
                let seen = RcBlock::new(|d: NonNull<ProtocolObject<dyn MTLDrawable>>| {
                    // SAFETY: Metal passes the drawable, alive for this call.
                    let at = unsafe { d.as_ref() }.presentedTime();
                    // 0 means that it isn't known. That is so for the picture that
                    // comes up together with the window. The one after it counts
                    // instead, so the result can be one refresh too high.
                    if at > 0. {
                        PRESENTED.lock().unwrap().push(at);
                    } else {
                        UNTIMED.fetch_add(1, Ordering::Relaxed);
                    }
                });
                // SAFETY: the block captures nothing and Metal copies it.
                unsafe { d.addPresentedHandler(RcBlock::as_ptr(&seen)) };
            }
            d
        }
    }
);

/// Notes that opening the popup has got this far.
pub fn mark(what: &'static str) {
    if on() {
        MARKS.lock().unwrap().push((what, uptime()));
    }
}

/// Nothing is known of the picture that comes up with the window, so there have
/// to be more after it.
pub fn draw_again(window: &gpui::Window, times: u32) {
    window.on_next_frame(move |window, _| {
        window.refresh();
        if times > 1 {
            draw_again(window, times - 1);
        }
    });
}

/// Time since this process began, before any of our code ran.
fn since_start() -> f64 {
    // SAFETY: the buffer is as large as we say.
    let began = unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let size = size_of_val(&info) as i32;
        let pid = std::process::id() as i32;
        libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size);
        info.pbi_start_tvsec as f64 * 1e3 + info.pbi_start_tvusec as f64 / 1e3
    };
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    now.as_secs_f64() * 1e3 - began
}

/// Call with the icon just made. It is on screen a little later.
pub async fn started(icon: &MenuBarIcon, cx: &AsyncApp) {
    let icon_made = since_start();
    while !icon.visible() && since_start() < icon_made + 3000. {
        pause(1, cx).await;
    }
    *STARTED.lock().unwrap() = Started {
        icon_made,
        icon_visible: since_start(),
    };
}

async fn pause(ms: u64, cx: &AsyncApp) {
    cx.background_executor()
        .timer(Duration::from_millis(ms))
        .await;
}

#[derive(Serialize)]
struct Opened {
    /// From the press to the first picture on the display, in milliseconds.
    first_frame: Option<f64>,
    /// What our own part of that took, from the press as well.
    marks: Vec<(&'static str, f64)>,
    /// Of the display that it was on.
    refresh_hz: f64,
    /// How many pictures came back without a time.
    untimed: u32,
    /// Between the pictures of the fade when it closes.
    gaps: Vec<f64>,
    visible_for: f64,
}

#[derive(Serialize)]
struct Rest {
    what: &'static str,
    seconds: f64,
    footprint_mb: f64,
    cpu_percent: f64,
    wakeups_per_second: f64,
}

#[derive(Serialize)]
struct Report {
    started: Started,
    opened: Vec<Opened>,
    rests: Vec<Rest>,
}

/// Memory, processor seconds, and wakeups so far.
fn usage() -> (f64, f64, f64) {
    // SAFETY: both fill in a structure of the kind they are asked for.
    unsafe {
        let mut r: libc::rusage_info_v4 = std::mem::zeroed();
        let pid = std::process::id() as i32;
        libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, (&raw mut r).cast());
        let mut u: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut u);
        let seconds = |t: libc::timeval| t.tv_sec as f64 + f64::from(t.tv_usec) / 1e6;
        (
            r.ri_phys_footprint as f64 / 1024. / 1024.,
            seconds(u.ru_utime) + seconds(u.ru_stime),
            r.ri_interrupt_wkups as f64,
        )
    }
}

async fn rest(what: &'static str, ms: u64, cx: &AsyncApp) -> Rest {
    let (began, before) = (uptime(), usage());
    pause(ms, cx).await;
    let (seconds, after) = (uptime() - began, usage());
    Rest {
        what,
        seconds,
        footprint_mb: after.0,
        cpu_percent: (after.1 - before.1) / seconds * 100.,
        wakeups_per_second: (after.2 - before.2) / seconds,
    }
}

/// The times of the pictures since then, in order.
fn pictures(since: f64) -> Vec<f64> {
    let mut at = std::mem::take(&mut *PRESENTED.lock().unwrap());
    at.retain(|t| *t > since);
    at.sort_by(f64::total_cmp);
    at
}

async fn open(icon: &MenuBarIcon, panel: &Panel, cx: &AsyncApp) -> Opened {
    PRESENTED.lock().unwrap().clear();
    MARKS.lock().unwrap().clear();
    UNTIMED.store(0, Ordering::Relaxed);
    let pressed = uptime();
    icon.click();
    // After a long rest the frames themselves take a while to come.
    while PRESENTED.lock().unwrap().is_empty() && uptime() < pressed + 1.5 {
        pause(20, cx).await;
    }
    pause(100, cx).await;
    let marks = std::mem::take(&mut *MARKS.lock().unwrap()).into_iter();
    Opened {
        first_frame: pictures(pressed).first().map(|t| (t - pressed) * 1e3),
        marks: marks.map(|(w, t)| (w, (t - pressed) * 1e3)).collect(),
        refresh_hz: panel.refresh_rate(),
        untimed: UNTIMED.load(Ordering::Relaxed),
        gaps: Vec::new(),
        visible_for: pressed,
    }
}

async fn close(icon: &MenuBarIcon, mut o: Opened, cx: &AsyncApp) -> Opened {
    let pressed = uptime();
    icon.press();
    pause(FADE_MS + 60, cx).await;
    let gaps = pictures(pressed);
    let gaps = gaps.windows(2).map(|w| (w[1] - w[0]) * 1e3);
    o.gaps = gaps.filter(|g| *g > 250. / o.refresh_hz).collect();
    o.visible_for = pressed + FADE_MS as f64 / 1e3 - o.visible_for;
    o
}

pub async fn run(
    icon: &MenuBarIcon,
    window: &PopupWindow,
    (cycles, resting): (u32, Duration),
    file: &Path,
    cx: &AsyncApp,
) {
    let panel = &window.panel;
    ON.store(true, Ordering::Relaxed);
    if let Some(layer) = panel
        .view
        .layer()
        .filter(|l| l.class() == CAMetalLayer::class())
    {
        let layer: &AnyObject = &layer;
        // SAFETY: a subclass without storage of its own.
        unsafe { AnyObject::set_class(layer, TimedLayer::class()) };
    }
    let long = resting.as_millis() as u64;
    let mut report = Report {
        started: *STARTED.lock().unwrap(),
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
        let o = open(icon, panel, cx).await;
        if long > 0 && i + 1 == cycles {
            report.rests.push(rest("open", 4000, cx).await);
        }
        report.opened.push(close(icon, o, cx).await);
        pause(250, cx).await;
    }
    if long > 0 {
        report
            .rests
            .push(rest("closed", long.min(20_000), cx).await);
    }
    report.started = *STARTED.lock().unwrap();
    println!("{}", summary(&report.opened));
    let written = serde_json::to_vec_pretty(&report).map_err(std::io::Error::other);
    if let Err(e) = written.and_then(|json| std::fs::write(file, json)) {
        eprintln!("Can't write what was measured: {e}");
    }
}

/// Every time together with the display it was measured on.
fn summary(opened: &[Opened]) -> String {
    let mut rates: Vec<_> = opened.iter().map(|o| o.refresh_hz.round() as u32).collect();
    rates.sort();
    rates.dedup();
    let of = |rate: u32| {
        let there = opened
            .iter()
            .filter(|o| o.refresh_hz.round() as u32 == rate);
        let mut times: Vec<_> = there.filter_map(|o| o.first_frame).collect();
        times.sort_by(f64::total_cmp);
        match times.as_slice() {
            [] => format!("At {rate} Hz: no times"),
            all => format!(
                "At {rate} Hz: {} times, median {:.0} ms, worst {:.0} ms",
                all.len(),
                all[all.len() / 2],
                all[all.len() - 1]
            ),
        }
    };
    rates.into_iter().map(of).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_come_with_their_display() {
        let opened = |refresh_hz, ms| Opened {
            first_frame: ms,
            marks: vec![],
            refresh_hz,
            untimed: 0,
            gaps: vec![],
            visible_for: 0.,
        };
        let all = [
            opened(59.94, Some(70.)),
            opened(180., Some(45.)),
            opened(60., Some(80.)),
            opened(60., None),
        ];
        assert_eq!(
            summary(&all),
            "At 60 Hz: 2 times, median 80 ms, worst 80 ms\n\
             At 180 Hz: 1 times, median 45 ms, worst 45 ms"
        );
    }
}
