//! How fast, and how much it costs. Times come from the daemons' own trace
//! events, which share one clock.

use crate::{
    lab::*,
    report::{Report, limits},
};
use clippond_core::{
    api::{Delivery, Stage},
    control::{Client, Fake},
};
use std::{
    process::{Command, Stdio},
    time::Instant,
};

pub fn percentile(sorted: &[f64], p: usize) -> f64 {
    sorted[(sorted.len() * p).div_ceil(100).max(1) - 1]
}

fn two() -> (Daemon, Daemon) {
    let (a, b) = (Daemon::start("alpha"), Daemon::start("beta"));
    pair(&a, &b);
    (a, b)
}

/// From being noticed on one side to being on the clipboard of the other.
fn send(a: &Daemon, b: &Daemon, what: Fake) -> (f64, f64) {
    let c = a.copy(what);
    let written = b.stage(&c, Stage::Written, secs(10));
    let confirmed = a.stage(&c, Stage::Confirmed, secs(10));
    (between(c.at, written), between(c.at, confirmed))
}

pub fn text(r: &mut Report) {
    let (a, b) = two();
    // Back to back, and then as when a person copies, with everything asleep
    // in between.
    for (gap, how) in [(0, "back to back"), (10, "10 ms apart")] {
        let mut times = Vec::new();
        let mut confirmed = Vec::new();
        for i in 0..1000 {
            let (t, c) = send(&a, &b, Fake::CopyText(format!("clip {i:0>90} {how}")));
            times.push(t);
            confirmed.push(c);
            std::thread::sleep(ms(gap));
        }
        times.sort_by(f64::total_cmp);
        confirmed.sort_by(f64::total_cmp);
        r.info(
            format!("1,000 clips {how}, p50"),
            percentile(&times, 50),
            "ms",
        );
        r.info(
            format!("1,000 clips {how}, p95"),
            percentile(&times, 95),
            "ms",
        );
        let p99 = percentile(&times, 99);
        r.speed(
            format!("1,000 clips {how}, p99"),
            p99,
            "ms",
            limits(5.0, 10.0),
        );
        r.info(
            format!("1,000 clips {how}, confirmed p99"),
            percentile(&confirmed, 99),
            "ms",
        );
    }
    assert_eq!(b.look(|s| (s.writes(), s.missed)), (2000, 0));
    r.passed("each arrived once");
}

pub fn images(r: &mut Report) {
    let (a, b) = two();
    for (mb, n, limit) in [(2, 50, limits(50.0, 100.0)), (10, 20, limits(150.0, 150.0))] {
        let mut times = Vec::new();
        for seed in 0..n {
            let what = Fake::CopyNoise {
                png: true,
                bytes: mb << 20,
                seed,
            };
            times.push(send(&a, &b, what).0);
            std::thread::sleep(ms(20));
        }
        assert_eq!(a.contents(), b.contents());
        times.sort_by(f64::total_cmp);
        r.info(
            format!("{mb} MB image x{n}, p50"),
            percentile(&times, 50),
            "ms",
        );
        r.speed(
            format!("{mb} MB image x{n}, p95"),
            percentile(&times, 95),
            "ms",
            limit,
        );
    }
}

pub fn text_during_an_image(r: &mut Report) {
    let proxy = Proxy::start();
    let a = proxy.device("alpha", &["lan"]).start();
    let b = proxy.device("beta", &["lan"]).start();
    pair(&a, &b);
    proxy.tell("rate lan 50000000");
    proxy.tell("delay lan 3");
    let image = |seed| {
        a.copy(Fake::CopyNoise {
            png: true,
            bytes: 10 << 20,
            seed,
        })
    };

    let alone = image(1000);
    let took = between(alone.at, b.receives(&alone, secs(10)));
    r.info("10 MB image at 50 Mbit/s", took, "ms");

    let mut dice = Dice::new("text-during-image");
    let mut times = Vec::new();
    for i in 0..20 {
        let c = image(i);
        a.until("the image is on its way", secs(5), |s| {
            let last = s.view.as_ref()?.last.as_ref()?;
            let sending = |d: &Delivery| matches!(d, Delivery::Sending { sent: 1.., .. });
            (last.id == c.id && last.deliveries.iter().any(|(_, d)| sending(d))).then_some(())
        });
        std::thread::sleep(ms(dice.below(400)));
        // From either side, as the line is shared.
        let (from, to) = if i % 2 == 0 { (&a, &b) } else { (&b, &a) };
        let text = from.copy_text(format!("text {i}"));
        times.push(between(text.at, to.receives(&text, secs(5))));
        assert_eq!(
            b.times_written(&c),
            0,
            "the image was done before the text was copied"
        );
    }
    times.sort_by(f64::total_cmp);
    r.info("text during it x20, p50", percentile(&times, 50), "ms");
    r.speed(
        "text during it x20, p95",
        percentile(&times, 95),
        "ms",
        limits(100.0, 100.0),
    );
}

pub fn startup(r: &mut Report) {
    let time = |f: &mut dyn FnMut()| {
        let mut times: Vec<_> = (0..10)
            .map(|_| {
                let start = Instant::now();
                f();
                start.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        times.sort_by(f64::total_cmp);
        percentile(&times, 50)
    };
    let d = Daemon::start("alpha");
    let status = time(&mut || assert_eq!(cli(&d.dir, &["status"], "").code, Some(0)));
    r.info("clippond status, p50", status, "ms");
    let mut setup = Some(d.kill());
    let daemon = time(&mut || {
        let s = setup.take().unwrap();
        let process = Process::start(&mut s.command());
        while Client::connect(&s.dir).unwrap().is_none() {
            std::thread::sleep(ms(1));
        }
        drop(process);
        setup = Some(s);
    });
    r.info("daemon start to first answer, p50", daemon, "ms");
    let size = std::fs::metadata(binary()).unwrap().len();
    r.info("size of the program", size as f64 / 1e6, "MB");
    let mut version = Command::new(binary());
    version.arg("--version").stdout(Stdio::null());
    let version = time(&mut || assert!(Process::start(&mut version).wait(secs(5)).success()));
    r.info("clippond --version, p50", version, "ms");
}

#[cfg(not(target_os = "macos"))]
pub fn footprint(_: &mut Report) {}

/// With two devices connected and nothing being copied.
#[cfg(target_os = "macos")]
pub fn footprint(r: &mut Report) {
    let all = ["alpha", "beta", "gamma"].map(Daemon::start);
    let [a, b, c] = &all;
    pair(a, b);
    pair(a, c);
    meet(&[a, b, c]);
    for i in 0..20 {
        a.copy_text(format!("some use {i}"));
        std::thread::sleep(ms(20));
    }
    std::thread::sleep(secs(3));
    // Several heartbeats long.
    let window = secs(15);
    let before = all.each_ref().map(|d| usage(d.process.pid()));
    std::thread::sleep(window);
    let after = all.each_ref().map(|d| usage(d.process.pid()));
    let most = |f: &dyn Fn(usize) -> f64| (0..all.len()).map(f).fold(0.0, f64::max);
    let per_second = |n: u64| n as f64 / window.as_secs_f64();
    let memory = most(&|i| after[i].footprint as f64 / (1 << 20) as f64);
    let name = daemon_name();
    r.judge(
        format!("{name} memory, two devices connected"),
        memory,
        "MB",
        limits(30.0, 45.0),
    );
    let cpu = most(&|i| per_second(after[i].cpu_ns - before[i].cpu_ns) / 1e7);
    r.info("idle CPU, two devices connected", cpu, "% core");
    let wakeups = most(&|i| per_second(after[i].wakeups - before[i].wakeups));
    r.info("idle wakeups, two devices connected", wakeups, "/s");

    for seed in 0..5 {
        let image = a.copy(Fake::CopyNoise {
            png: true,
            bytes: 10 << 20,
            seed,
        });
        for d in [b, c] {
            d.receives(&image, secs(10));
        }
    }
    let text = a.copy_text("something small");
    for d in [b, c] {
        d.receives(&text, secs(5));
    }
    std::thread::sleep(secs(3));
    // The others' pretend clipboards keep all they were given, for the tests.
    let memory = usage(a.process.pid()).footprint as f64 / (1 << 20) as f64;
    r.info(
        format!("{name} memory after sending five 10 MB images, then text"),
        memory,
        "MB",
    );
}

#[cfg(target_os = "macos")]
struct Usage {
    footprint: u64,
    cpu_ns: u64,
    wakeups: u64,
}

#[cfg(target_os = "macos")]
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
    let ticks = info.ri_user_time + info.ri_system_time;
    Usage {
        footprint: info.ri_phys_footprint,
        cpu_ns: ticks * u64::from(base.numer) / u64::from(base.denom),
        wakeups: info.ri_interrupt_wkups,
    }
}
