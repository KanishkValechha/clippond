//! Real daemons as separate processes, driven the way a person would drive
//! them. Everything stays on 127.0.0.1, in temporary profiles, with pretend
//! clipboards or private pasteboards. The real clipboard is never touched.
//!
//! Run it with `scripts/e2e.sh [name ...]`. A name picks the scenarios it is
//! part of. These environment variables matter:
//!
//! - `CLIPSYNC_BIN`: the command line to test, instead of the one just built
//! - `CLIPSYNC_PROXY`: the same for the proxy
//! - `CLIPSYNC_DAEMON`: a program to run each device in, such as the desktop
//!   app, instead of `clipsync daemon`. docs/DESIGN.md says what it must accept
//! - `CLIPSYNC_DAEMON_ARGS`: arguments that come before all others there
//! - `CLIPSYNC_OTHER_APP`: the same for the program that plays other apps
//! - `CLIPSYNC_STRESS_SECS`: how long an app copies without a break, 20 if unset
//! - `CLIPSYNC_RESULTS`: write the results here as JSON
//! - `CLIPSYNC_LOOP_SECS`: how long three devices copy at random, 20 if unset
//! - `CLIPSYNC_SEED`: repeats the random choices of an earlier run
//!
//! Exits with 0 if all is well, 1 if something failed, and 2 if it was started
//! with a mistake.

mod faults;
mod lab;
#[cfg(target_os = "macos")]
mod pasteboard;
mod speed;
mod whole;

use clipsync_core::control::About;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    process::ExitCode,
    sync::OnceLock,
    time::Instant,
};

/// What the program under test says about itself.
static ABOUT: OnceLock<About> = OnceLock::new();

fn about() -> &'static About {
    ABOUT.get_or_init(lab::about)
}

/// What a scenario found out.
#[derive(Default)]
pub struct Report {
    rows: Vec<Row>,
}

struct Row {
    scenario: &'static str,
    what: String,
    /// None for something that is simply right or wrong.
    value: Option<(f64, &'static str)>,
    limits: Option<Limits>,
    verdict: Verdict,
}

#[derive(Clone, Copy)]
pub struct Limits {
    pub target: f64,
    pub fail_above: f64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Verdict {
    Ok,
    /// Between the target and the limit.
    Slow,
    Fail,
    /// Measured and not judged.
    Info,
}

/// Over `target` is a pity, and over `fail_above` is a failure.
pub const fn limits(target: f64, fail_above: f64) -> Limits {
    Limits { target, fail_above }
}

impl Report {
    /// Something that would have panicked if it had gone wrong.
    pub fn passed(&mut self, what: impl Into<String>) {
        self.push(what.into(), None, None, Verdict::Ok);
    }
    pub fn info(&mut self, what: impl Into<String>, value: f64, unit: &'static str) {
        self.push(what.into(), Some((value, unit)), None, Verdict::Info);
    }
    pub fn judge(&mut self, what: impl Into<String>, value: f64, unit: &'static str, l: Limits) {
        let verdict = match value {
            v if v <= l.target => Verdict::Ok,
            v if v <= l.fail_above => Verdict::Slow,
            _ => Verdict::Fail,
        };
        self.push(what.into(), Some((value, unit)), Some(l), verdict);
    }
    /// How fast the code is says little unless it was built to be fast.
    pub fn speed(&mut self, what: impl Into<String>, value: f64, unit: &'static str, l: Limits) {
        if about().debug_build {
            self.info(what, value, unit);
        } else {
            self.judge(what, value, unit, l);
        }
    }
    /// The slowest of several rounds is the one that counts.
    pub fn worst(&mut self, what: &str, rounds: &[f64], l: Limits) {
        let worst = rounds.iter().copied().fold(0.0, f64::max);
        self.judge(format!("{what}, worst of {}", rounds.len()), worst, "ms", l);
    }
    fn push(
        &mut self,
        what: String,
        value: Option<(f64, &'static str)>,
        limits: Option<Limits>,
        verdict: Verdict,
    ) {
        self.rows.push(Row {
            scenario: "",
            what,
            value,
            limits,
            verdict,
        });
    }
}

struct Scenario {
    name: &'static str,
    /// Needs the computer to itself, because it measures milliseconds.
    alone: bool,
    run: fn(&mut Report),
}

const fn alone(name: &'static str, run: fn(&mut Report)) -> Scenario {
    Scenario {
        name,
        alone: true,
        run,
    }
}
/// These mostly wait, so they can all wait at once.
const fn together(name: &'static str, run: fn(&mut Report)) -> Scenario {
    Scenario {
        name,
        alone: false,
        run,
    }
}

const ALL: &[Scenario] = &[
    alone("text", speed::text),
    alone("images", speed::images),
    alone("text-during-image", speed::text_during_an_image),
    #[cfg(target_os = "macos")]
    alone("pasteboard-text", pasteboard::text),
    #[cfg(target_os = "macos")]
    alone("pasteboard-images", pasteboard::images),
    alone("startup", speed::startup),
    together("footprint", speed::footprint),
    #[cfg(target_os = "macos")]
    together("pasteboard-formats", pasteboard::formats),
    #[cfg(target_os = "macos")]
    together("pasteboard-stuck-app", pasteboard::a_stuck_app),
    #[cfg(target_os = "macos")]
    together("pasteboard-stress", pasteboard::copies_without_a_break),
    #[cfg(target_os = "macos")]
    together("pasteboard-crash", pasteboard::crashes),
    #[cfg(target_os = "macos")]
    together("copied-while-off", pasteboard::copied_while_off),
    together("pairing", whole::pairing),
    together("commands", whole::commands),
    together("watch", whole::watch_after_being_cut_off),
    together("embedded", whole::embedded_in_an_app),
    together("old-clip", whole::a_clip_too_old_to_come_by_itself),
    together("frozen-idle", faults::frozen_while_idle),
    together("frozen-sending", faults::frozen_while_sending),
    together("crash", faults::crash_and_return),
    together("mdns", faults::found_by_mdns_alone),
    together("silent-cut-idle", faults::silent_cut_while_idle),
    together("silent-cut-sending", faults::silent_cut_while_sending),
    together("lan-to-vpn-broken", faults::lan_breaks),
    together("lan-to-vpn-silent", faults::lan_goes_silent),
    together("three-devices", whole::three_devices),
    together("removal", whole::removal_while_offline),
    together("shutdown", whole::shutdown),
    together("cleanup", whole::a_panic_leaves_nothing_running),
];

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args()
        .skip(1)
        .filter(|a| !a.starts_with("--"))
        .collect();
    if std::env::args().any(|a| a == "--list") {
        for s in ALL {
            println!("{}: test", s.name);
        }
        return ExitCode::SUCCESS;
    }
    let unknown: Vec<_> = args
        .iter()
        .filter(|a| !ALL.iter().any(|s| s.name.contains(a.as_str())))
        .collect();
    if !unknown.is_empty() {
        eprintln!("No scenario is called {unknown:?}. There are:");
        for s in ALL {
            eprintln!("  {}", s.name);
        }
        return ExitCode::from(2);
    }
    if let Err(why) = lab::check_paths() {
        eprintln!("{why}");
        return ExitCode::from(2);
    }
    respect_hangups();
    let chosen: Vec<_> = ALL
        .iter()
        .filter(|s| args.is_empty() || args.iter().any(|a| s.name.contains(a.as_str())))
        .collect();
    let load = load_average();
    println!(
        "Testing {}, load average {}",
        lab::binary().display(),
        show_load(load)
    );
    // Before anything is measured.
    let About {
        version,
        debug_build,
    } = about();
    let kind = if *debug_build {
        "a debug build"
    } else {
        "a release build"
    };
    println!("The {} is version {version}, {kind}", lab::daemon_name());

    let mut rows = Vec::new();
    for s in chosen.iter().filter(|s| s.alone) {
        rows.extend(attempt(s));
    }
    std::thread::scope(|scope| {
        let others = chosen.iter().filter(|s| !s.alone);
        let running: Vec<_> = others.map(|s| scope.spawn(|| attempt(s))).collect();
        for r in running {
            rows.extend(r.join().expect("panics are caught inside"));
        }
    });
    let left = lab::leftovers();
    let mut last = Report::default();
    if left.is_empty() {
        last.passed("no process is left over");
    } else {
        last.push(
            format!("processes left over: {left:?}"),
            None,
            None,
            Verdict::Fail,
        );
    }
    rows.extend(last.rows.into_iter().map(|r| Row {
        scenario: "cleanup",
        ..r
    }));

    let loads = [load, load_average()];
    print_table(&rows, loads);
    if let Some(path) = lab::results() {
        std::fs::write(path, as_json(&rows, loads)).expect("the results can be written");
    }
    if rows.iter().any(|r| r.verdict == Verdict::Fail) {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Under `nohup` every program started here would ignore the signal too, and one
/// scenario needs them not to. A signal with a handler is not passed on.
fn respect_hangups() {
    extern "C" fn nothing(_: i32) {}
    let handler = nothing as extern "C" fn(i32);
    // SAFETY: a handler that does nothing is safe at any moment.
    unsafe {
        let before = libc::signal(libc::SIGHUP, handler as libc::sighandler_t);
        if before != libc::SIG_IGN {
            libc::signal(libc::SIGHUP, before);
        }
    }
}

/// Runs one, and turns a panic into a failure that keeps what came before.
fn attempt(s: &Scenario) -> Vec<Row> {
    let start = Instant::now();
    let mut report = Report::default();
    if let Err(e) = catch_unwind(AssertUnwindSafe(|| (s.run)(&mut report))) {
        let why = e.downcast_ref::<String>().map(String::as_str);
        let why = why
            .or_else(|| e.downcast_ref::<&str>().copied())
            .unwrap_or("it panicked");
        let first = why
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(90)
            .collect();
        report.push(first, None, None, Verdict::Fail);
    }
    println!("{} took {:.1} s", s.name, start.elapsed().as_secs_f64());
    report
        .rows
        .into_iter()
        .map(|r| Row {
            scenario: s.name,
            ..r
        })
        .collect()
}

fn load_average() -> [f64; 3] {
    let mut l = [0.0; 3];
    // SAFETY: there is room for the three numbers asked for.
    unsafe { libc::getloadavg(l.as_mut_ptr(), 3) };
    l
}

fn show_load(l: [f64; 3]) -> String {
    l.map(|n| format!("{n:.1}")).join(" ")
}

fn number(v: f64) -> String {
    if v < 10.0 {
        format!("{v:.2}")
    } else {
        format!("{v:.0}")
    }
}

fn print_table(rows: &[Row], loads: [[f64; 3]; 2]) {
    let wide = |f: fn(&Row) -> usize| rows.iter().map(f).max().unwrap_or(0);
    let (a, b) = (wide(|r| r.scenario.len()), wide(|r| r.what.len()));
    println!();
    println!(
        "{:a$}  {:b$}  {:>12}  {:>8}  {:>8}",
        "", "", "measured", "target", "limit"
    );
    for r in rows {
        let value = r
            .value
            .map(|(v, unit)| format!("{} {unit}", number(v)))
            .unwrap_or_default();
        let (target, limit) = match r.limits {
            Some(l) => (number(l.target), number(l.fail_above)),
            None => Default::default(),
        };
        let verdict = match r.verdict {
            Verdict::Ok => "ok",
            Verdict::Slow => "SLOW",
            Verdict::Fail => "FAIL",
            Verdict::Info => "",
        };
        let line = format!(
            "{:a$}  {:b$}  {value:>12}  {target:>8}  {limit:>8}  {verdict}",
            r.scenario, r.what
        );
        println!("{}", line.trim_end());
    }
    println!();
    println!(
        "Load average {} before and {} after",
        show_load(loads[0]),
        show_load(loads[1])
    );
    if about().debug_build {
        println!("This is a debug build, so speed is not judged. Use scripts/e2e.sh for that.");
    }
}

fn as_json(rows: &[Row], loads: [[f64; 3]; 2]) -> String {
    use serde_json::json;
    let unix_s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let rows: Vec<_> = rows
        .iter()
        .map(|r| {
            json!({
                "scenario": r.scenario,
                "what": r.what,
                "value": r.value.map(|(v, _)| v),
                "unit": r.value.map(|(_, u)| u),
                "target": r.limits.map(|l| l.target),
                "fail_above": r.limits.map(|l| l.fail_above),
                "verdict": format!("{:?}", r.verdict).to_lowercase(),
            })
        })
        .collect();
    let all = json!({
        "finished_unix_s": unix_s.map_or(0, |d| d.as_secs()),
        "program": lab::binary(),
        "daemon": lab::daemon_name(),
        "version": about().version,
        "release_build": !about().debug_build,
        "load_before": loads[0],
        "load_after": loads[1],
        "results": rows,
    });
    format!("{all:#}\n")
}
