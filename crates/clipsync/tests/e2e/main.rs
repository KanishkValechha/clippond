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

mod clips;
mod commands;
mod faults;
mod lab;
mod pairing;
#[cfg(target_os = "macos")]
mod pasteboard;
mod report;
mod speed;

use report::{Report, Row, Verdict, as_json, load_average, print_table, show_load};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    process::ExitCode,
    time::Instant,
};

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
    together("pairing", pairing::pairing),
    together("commands", commands::commands),
    together("watch", commands::watch_after_being_cut_off),
    together("embedded", pairing::embedded_in_an_app),
    together("old-clip", clips::a_clip_too_old_to_come_by_itself),
    together("frozen-idle", faults::frozen_while_idle),
    together("frozen-sending", faults::frozen_while_sending),
    together("crash", faults::crash_and_return),
    together("mdns", faults::found_by_mdns_alone),
    together("silent-cut-idle", faults::silent_cut_while_idle),
    together("silent-cut-sending", faults::silent_cut_while_sending),
    together("lan-to-vpn-broken", faults::lan_breaks),
    together("lan-to-vpn-silent", faults::lan_goes_silent),
    together("three-devices", clips::three_devices),
    together("removal", pairing::removal_while_offline),
    together("shutdown", commands::shutdown),
    together("cleanup", commands::a_panic_leaves_nothing_running),
];

fn main() -> ExitCode {
    if std::env::args().any(|a| a == "--list") {
        for s in ALL {
            println!("{}: test", s.name);
        }
        return ExitCode::SUCCESS;
    }
    let chosen = match choose() {
        Ok(chosen) => chosen,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::from(2);
        }
    };
    respect_hangups();
    let load = load_average();
    println!(
        "Testing {}, load average {}",
        lab::binary().display(),
        show_load(load)
    );
    // Before anything is measured.
    let about = lab::about();
    let kind = if about.debug_build {
        "a debug build"
    } else {
        "a release build"
    };
    let (name, version) = (lab::daemon_name(), &about.version);
    println!("The {name} is version {version}, {kind}");

    let rows = run_all(&chosen);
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

/// The scenarios named on the command line, or all of them. Fails with what is
/// wrong with how this was started.
fn choose() -> Result<Vec<&'static Scenario>, String> {
    let names: Vec<_> = std::env::args()
        .skip(1)
        .filter(|a| !a.starts_with("--"))
        .collect();
    let unknown: Vec<_> = names
        .iter()
        .filter(|n| !ALL.iter().any(|s| s.name.contains(n.as_str())))
        .collect();
    if !unknown.is_empty() {
        let known: String = ALL.iter().map(|s| format!("\n  {}", s.name)).collect();
        return Err(format!(
            "No scenario is called {unknown:?}. There are:{known}"
        ));
    }
    lab::check_paths()?;
    Ok(ALL
        .iter()
        .filter(|s| names.is_empty() || names.iter().any(|n| s.name.contains(n.as_str())))
        .collect())
}

/// First those that need the computer to themselves, then all others at once.
fn run_all(chosen: &[&'static Scenario]) -> Vec<Row> {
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
    let mut last = Report::new("cleanup");
    if left.is_empty() {
        last.passed("no process is left over");
    } else {
        last.failed(format!("processes left over: {left:?}"));
    }
    rows.extend(last.rows);
    rows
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
    let mut report = Report::new(s.name);
    if let Err(e) = catch_unwind(AssertUnwindSafe(|| (s.run)(&mut report))) {
        let why = e.downcast_ref::<String>().map(String::as_str);
        let why = why
            .or_else(|| e.downcast_ref::<&str>().copied())
            .unwrap_or("it panicked");
        let first = why.lines().next().unwrap_or_default();
        report.failed(first.chars().take(90).collect::<String>());
    }
    println!("{} took {:.1} s", s.name, start.elapsed().as_secs_f64());
    report.rows
}
