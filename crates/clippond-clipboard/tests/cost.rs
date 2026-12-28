//! What the clipboard costs: on macOS the helper, and how long it holds out, on
//! Linux the thread. Run it as it ships:
//!
//!   cargo test --release -p clippond-clipboard --features testing --test cost
//!
//! Names of parts can follow after `--`. `CLIPPOND_STRESS_SECS` sets how long the
//! stress on macOS lasts, 20 if unset. Private clipboards only.

#[cfg(target_os = "linux")]
#[path = "cost/linux.rs"]
mod linux;

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    linux::main()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    macos::main()
}

#[cfg(target_os = "macos")]
mod macos {
    use clippond_clipboard::{
        conformance::{Act, Content, OtherApp, World, noise, unique_name},
        macos::{MacClipboard, Options, Pasteboard, helper::nobody_there, now, pace::Input},
        *,
    };
    use std::{
        path::Path,
        process::ExitCode,
        sync::{
            atomic::{AtomicBool, Ordering::Relaxed},
            mpsc::{self, Receiver},
        },
        time::{Duration, Instant},
    };

    const HELPER: &str = env!("CARGO_BIN_EXE_clippond-clipboard-helper");
    const OTHER_APP: &str = env!("CARGO_BIN_EXE_clippond-other-app");
    const MB: f64 = (1 << 20) as f64;

    static FAILED: AtomicBool = AtomicBool::new(false);

    const fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    pub fn main() -> ExitCode {
        if cfg!(debug_assertions) {
            println!("Skipped: the limits are for the release build. Add --release.");
            return ExitCode::SUCCESS;
        }
        let all: &[(&str, fn())] = &[
            ("delay", delay),
            ("hands", hands),
            ("states", states),
            ("memory", memory),
            ("images", images),
            ("stress", stress),
        ];
        let args: Vec<_> = std::env::args()
            .skip(1)
            .filter(|a| !a.starts_with("--"))
            .collect();
        println!("Load average {}", load());
        for (_, run) in all
            .iter()
            .filter(|(n, _)| args.is_empty() || args.iter().any(|a| a == n))
        {
            run();
        }
        println!("Load average {}", load());
        if FAILED.load(Relaxed) {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        }
    }

    fn load() -> String {
        let mut l = [0.0; 3];
        // SAFETY: there is room for the three numbers asked for.
        unsafe { libc::getloadavg(l.as_mut_ptr(), 3) };
        l.map(|n| format!("{n:.1}")).join(" ")
    }

    fn judge(what: &str, value: f64, unit: &str, target: f64, fail_above: f64) {
        let verdict = match value {
            v if v <= target => "ok",
            v if v <= fail_above => "OVER TARGET",
            _ => {
                FAILED.store(true, Relaxed);
                "FAIL"
            }
        };
        println!("{what:52} {value:8.3} {unit:4} target {target}, limit {fail_above}: {verdict}");
    }

    struct Pair {
        clipboard: MacClipboard,
        events: Receiver<Event>,
        // Last, so that the pasteboard goes after the helper.
        app: OtherApp,
    }

    fn pair(every: Option<Duration>) -> Pair {
        pair_with(HELPER, unique_name(), every)
    }

    fn pair_with(helper: &str, name: String, every: Option<Duration>) -> Pair {
        let app = OtherApp::start(Path::new(OTHER_APP), &name);
        let options = Options {
            helper: helper.into(),
            pasteboard: Pasteboard::Named(name),
            every,
        };
        let clipboard = MacClipboard::start(options).unwrap();
        let (tell, events) = mpsc::channel();
        clipboard.subscribe(Box::new(move |e| _ = tell.send(e)));
        events.recv_timeout(ms(5000)).expect("what is there now");
        Pair {
            clipboard,
            events,
            app,
        }
    }

    fn written(result: Result<WriteOutcome, WriteError>) -> Generation {
        match result {
            Ok(WriteOutcome::Written(g)) => g,
            other => panic!("not written: {other:?}"),
        }
    }

    impl Pair {
        fn changed(&self) -> Snapshot {
            loop {
                match self.events.recv_timeout(ms(5000)).expect("a change") {
                    Event::Changed(s) if s.own_clip.is_none() => return s,
                    _ => {}
                }
            }
        }
        fn usage(&self) -> Usage {
            usage(self.clipboard.helper_pid().expect("a helper") as i32)
        }
    }

    struct Usage {
        footprint: f64,
        peak: f64,
        cpu_ns: f64,
        wakeups: u64,
    }

    fn usage(pid: i32) -> Usage {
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
        let ticks = (info.ri_user_time + info.ri_system_time) as f64;
        Usage {
            footprint: info.ri_phys_footprint as f64 / MB,
            peak: info.ri_lifetime_max_phys_footprint as f64 / MB,
            cpu_ns: ticks * f64::from(base.numer) / f64::from(base.denom),
            // `ri_pkg_idle_wkups` counts those of them that woke the whole chip,
            // so adding it would count the same ones twice on a quiet computer.
            wakeups: info.ri_interrupt_wkups,
        }
    }

    fn clock_ns() -> u64 {
        let mut t = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `t` is a valid timespec for the call to fill in.
        unsafe { libc::clock_gettime(libc::CLOCK_UPTIME_RAW, &mut t) };
        t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
    }

    /// From a copy at a random moment until the app hears of it. That includes
    /// the 20 ms that the other app is given to finish.
    fn delay() {
        let mut p = pair(Some(ms(100)));
        let moments = noise(200, 7);
        let mut times: Vec<_> = moments
            .chunks(2)
            .map(|b| {
                let within = u64::from(u16::from_le_bytes([b[0], b[1]]));
                std::thread::sleep(ms(30) + Duration::from_micros(within * 100_000 / 65_536));
                let copied = p.app.copy_text("x").done_ns;
                p.changed();
                clock_ns().saturating_sub(copied) as f64 / 1e6
            })
            .collect();
        times.sort_by(f64::total_cmp);
        judge(
            "Copy to noticed, at a fixed 100 ms, median of 100",
            times[49],
            "ms",
            80.0,
            150.0,
        );
        judge("  p95", times[94], "ms", 120.0, 170.0);
        println!("{:52} {:8.1} ms", "  worst", times[99]);
    }

    /// From a copy by hand until the app hears of it, after somebody has read for
    /// a while without touching anything. The hands are pretended, and how often
    /// the helper looks is up to itself.
    fn hands() {
        const ROUNDS: usize = 12;
        let cases = [
            ("a click on Copy, after 5 s", 5, true, true),
            ("Command-C, after 5 s", 5, false, true),
            ("a click on Copy, after 90 s", 90, true, true),
            ("Command-C, after 90 s", 90, false, true),
            ("a click on Copy, after 5 min", 300, true, true),
            ("Command-C, after 5 min", 300, false, false),
            ("a click on Copy, after 20 min", 1200, true, false),
            ("Command-C, after 20 min", 1200, false, false),
        ];
        let measure = |(what, read_for, by_mouse, judged): (&'static str, u64, bool, bool)| {
            let name = unique_name();
            let quiet = || {
                let ago = Some(now().saturating_sub(Duration::from_secs(read_for)));
                World {
                    moved: ago,
                    pressed: ago,
                    clicked: ago,
                    ..World::default()
                }
            };
            quiet().save(&name);
            let mut p = pair_with(OTHER_APP, name.clone(), None);
            let moments = noise(ROUNDS, read_for + u64::from(by_mouse));
            let mut times: Vec<_> = moments
                .iter()
                .map(|&n| {
                    let mut w = quiet();
                    w.save(&name);
                    // Into the slow rhythm, and then to any moment within it.
                    std::thread::sleep(ms(1100 + u64::from(n) * 4));
                    if by_mouse {
                        for _ in 0..8 {
                            w.moved = Some(now());
                            w.save(&name);
                            std::thread::sleep(ms(50));
                        }
                        (w.pressed, w.button_held) = (Some(now()), true);
                        w.save(&name);
                        std::thread::sleep(ms(80));
                        (w.clicked, w.button_held) = (Some(now()), false);
                    } else {
                        (w.pressed, w.command_held) = (Some(now()), true);
                        w.save(&name);
                        std::thread::sleep(ms(120));
                        w.pressed = Some(now());
                    }
                    w.save(&name);
                    let copied = p.app.copy_text("x").done_ns;
                    p.changed();
                    clock_ns().saturating_sub(copied) as f64 / 1e6
                })
                .collect();
            times.sort_by(f64::total_cmp);
            World::forget(&name);
            (what, judged, times)
        };
        let all = std::thread::scope(|s| {
            let running: Vec<_> = cases
                .into_iter()
                .map(|c| s.spawn(move || measure(c)))
                .collect();
            running
                .into_iter()
                .map(|r| r.join().unwrap())
                .collect::<Vec<_>>()
        });
        for (what, judged, times) in all {
            println!(
                "{what:52} {:8.0} ms   median of {ROUNDS}",
                times[ROUNDS / 2]
            );
            let worst = times[ROUNDS - 1];
            if judged {
                judge("  worst", worst, "ms", 150.0, 250.0);
            } else {
                println!(
                    "{:52} {worst:8.0} ms   not judged, the first moment back",
                    "  worst"
                );
            }
        }
    }

    #[derive(PartialEq)]
    enum Now {
        Active,
        Untouched,
        Locked,
    }

    fn situation() -> Now {
        if nobody_there() {
            Now::Locked
        } else if Input::now().since_any < Duration::from_secs(60) {
            Now::Active
        } else {
            Now::Untouched
        }
    }

    /// Each state in a helper of its own, all at the same time.
    fn states() {
        let paused = pair(None);
        paused.clipboard.set_activity(Activity::Paused);
        let background = pair(None);
        background.clipboard.set_activity(Activity::Background);
        // CPU in percent and wakeups a second, each with a target and a limit.
        type Limits = [(f64, f64); 2];
        let active: Limits = [(0.12, 0.3), (12.0, 15.0)];
        let nothing: Limits = [(0.001, 0.005), (0.1, 0.3)];
        let slow: Limits = [(0.01, 0.03), (1.0, 1.5)];
        let fixed = |n| pair(Some(ms(n)));
        let all = [
            (
                "copying, every 25 ms",
                fixed(25),
                Some([(0.3, 0.6), (45.0, 60.0)]),
            ),
            ("somebody there, every 100 ms", fixed(100), Some(active)),
            (
                "untouched for 2 min, every 250 ms",
                fixed(250),
                Some([(0.05, 0.12), (5.0, 7.0)]),
            ),
            (
                "untouched for 10 min, every 1 s",
                fixed(1000),
                Some([(0.02, 0.05), (1.5, 2.5)]),
            ),
            ("no device, every 2 s", fixed(2000), Some(slow)),
            ("paused", paused, Some(nothing)),
            // Depends on what the user and the screen are doing.
            ("left to itself, a device connected", pair(None), None),
            ("left to itself, no device", background, None),
        ];
        // The check for a locked screen comes after ten seconds.
        std::thread::sleep(Duration::from_secs(13));
        let before: Vec<_> = all.iter().map(|(_, p, _)| p.usage()).collect();
        let window = Instant::now();
        let mut seen = Vec::new();
        while window.elapsed() < Duration::from_secs(30) {
            seen.push(situation());
            std::thread::sleep(Duration::from_secs(1));
        }
        let all_the_time = |s| seen.iter().all(|x| *x == s);
        for (i, ((name, p, limits), before)) in all.iter().zip(before).enumerate() {
            let after = p.usage();
            let secs = window.elapsed().as_secs_f64();
            let cpu = (after.cpu_ns - before.cpu_ns) / secs / 1e7;
            let wakeups = (after.wakeups - before.wakeups) as f64 / secs;
            let (name, limits) = match limits {
                Some(l) => (name.to_string(), Some(*l)),
                None if all_the_time(Now::Locked) => {
                    (format!("{name}, screen locked"), Some(nothing))
                }
                None if all_the_time(Now::Active) => (
                    format!("{name}, in use"),
                    Some(if i == 6 { active } else { slow }),
                ),
                None => (name.to_string(), None),
            };
            let what = format!("CPU, {name}");
            if let Some([c, w]) = limits {
                judge(&what, cpu, "%", c.0, c.1);
                judge("  wakeups", wakeups, "/s", w.0, w.1);
            } else {
                println!(
                    "{what:52} {cpu:8.3} %    NOT JUDGED, nobody used the computer throughout"
                );
                println!("{:52} {wakeups:8.3} /s", "  wakeups");
            }
            judge("  memory", after.footprint, "MB", 3.0, 10.0);
        }
    }

    fn memory() {
        let mut p = pair(Some(ms(100)));
        std::thread::sleep(ms(500));
        judge("Memory at the start", p.usage().footprint, "MB", 3.0, 10.0);
        let mut peak: f64 = 0.0;
        let timed = |what: &str, target, limit, f: &mut dyn FnMut()| {
            let start = Instant::now();
            f();
            judge(
                what,
                start.elapsed().as_secs_f64() * 1e3,
                "ms",
                target,
                limit,
            );
        };
        let big = ClipData::png(noise(50 << 20, 1));
        let mut at = Generation(p.app.act(Act::Contents).generation);
        let mut text = Vec::new();
        for i in 0..200 {
            let start = Instant::now();
            at = written(
                p.clipboard
                    .write(&ClipData::text(format!("{i}")), ClipId([1; 16]), at),
            );
            text.push(start.elapsed().as_secs_f64() * 1e3);
        }
        text.sort_by(f64::total_cmp);
        judge("Writing text, p95 of 200", text[189], "ms", 1.0, 10.0);
        for i in 0..4 {
            if i % 2 == 0 {
                timed("Writing 50 MB", 50.0, 200.0, &mut || {
                    at = written(p.clipboard.write(&big, ClipId([2; 16]), at));
                });
            } else {
                p.app.copy(&[(
                    "public.png",
                    Content::Noise {
                        bytes: 50 << 20,
                        seed: 1,
                    },
                )]);
                let s = p.changed();
                at = s.generation;
                timed("Reading 50 MB", 50.0, 200.0, &mut || {
                    let got = p
                        .clipboard
                        .read(s.generation, &[Format::Png], Limits::default());
                    assert!(got.is_ok_and(|d| d == big));
                });
            }
            peak = peak.max(p.usage().peak);
            std::thread::sleep(ms(1500));
            let now = p.usage().footprint;
            judge("  memory 1.5 s later", now, "MB", 3.0, 10.0);
        }
        println!("{:52} {peak:8.1} MB", "Highest in between");
        // Nothing was lost or made up on the way.
        assert!(
            p.events
                .try_iter()
                .all(|e| matches!(e, Event::Changed(s) if s.own_clip.is_some()))
        );
        p.app.copy_text("still there");
        at = p.changed().generation;
        for i in 0..2000 {
            at = written(
                p.clipboard
                    .write(&ClipData::text(format!("{i}")), ClipId([1; 16]), at),
            );
        }
        judge(
            "Memory after 2,000 small clips",
            p.usage().footprint,
            "MB",
            3.0,
            10.0,
        );
    }

    fn images() {
        let mut p = pair(Some(ms(20)));
        for round in 0..5 {
            p.app.copy(&[(
                "public.tiff",
                Content::Tiff {
                    width: 3000,
                    height: 2000,
                },
            )]);
            let s = p.changed();
            let start = Instant::now();
            let got = p
                .clipboard
                .read(s.generation, &[Format::Png], Limits::default())
                .unwrap();
            let took = start.elapsed().as_secs_f64() * 1e3;
            let what = format!(
                "TIFF of 3000x2000 to PNG of {:.1} MB, {round}",
                got.len() as f64 / MB
            );
            println!("{what:52} {took:8.0} ms");
        }
    }

    fn stress() {
        let set = std::env::var("CLIPPOND_STRESS_SECS")
            .ok()
            .and_then(|s| s.parse().ok());
        let secs: u64 = set.unwrap_or(20);
        let mut p = pair(Some(ms(25)));
        let helper = p.clipboard.helper_pid();
        let times = secs * 50;
        p.app.begin(&Act::Flood {
            every_ms: 20,
            times,
        });
        let last = format!("flood {times}");
        let (mut read, mut overtaken) = (0, 0);
        let start = Instant::now();
        loop {
            assert!(
                start.elapsed().as_secs() < secs + 10,
                "the last clip was lost"
            );
            let s = p.changed();
            match p
                .clipboard
                .read(s.generation, &[Format::Text], Limits::default())
            {
                Ok(d) if d.as_text() == Some(&last) => break,
                Ok(_) => read += 1,
                Err(ReadError::Changed) => overtaken += 1,
                Err(e) => {
                    let same = p.clipboard.helper_pid() == helper;
                    panic!(
                        "{e:?} after {:?}, same helper: {same}, {s:?}",
                        start.elapsed()
                    )
                }
            }
        }
        assert!(p.app.finish().well);
        assert_eq!(p.clipboard.helper_pid(), helper, "the helper crashed");
        println!(
            "Stress: {secs} s, {times} copies 20 ms apart, {read} read, {overtaken} overtaken \
             while being read, no crash, and the last one arrived"
        );
        judge("Memory after it", p.usage().footprint, "MB", 3.0, 10.0);
    }
}
