//! Two to four devices whose people, networks and computers do random things.
//! Afterwards everything heals, and what each clipboard holds is compared with
//! what a person who saw every copy being made would expect.
//!
//! Lives beside the other engine tests (`mod sim;` in tests/engine/main.rs).
//!
//! `CLIPSYNC_SEED=7 CLIPSYNC_SIMS=1` repeats one. The seed fixes the script and
//! the order of the device IDs. Keys and retry jitter still differ, so a rare
//! failure can need several goes.
//! `CLIPSYNC_SIM_WITH=cuts,skew,large,private,pauses,restarts,slow,unknown,`
//! `history,fails,crowd` chooses what may happen. `CLIPSYNC_SIM_SECS` limits the time spent.

mod clipboard;
mod judge;
mod people;
mod single_cases;
mod story;

use crate::*;
use std::{
    collections::{BTreeMap, HashSet},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};
use story::story;

const HOUR_MS: i64 = 3_600_000;

/// The longest one-way delay.
const MAX_DELAY_MS: u64 = 20;

#[derive(Clone, Copy, Default, Debug)]
struct May {
    cuts: bool,
    skew: bool,
    large: bool,
    private: bool,
    pauses: bool,
    restarts: bool,
    /// The clipboard takes a while to say what is on it, at every start and
    /// after every pause, and now and then what looks at it is replaced.
    slow: bool,
    /// People also copy what only its own app can paste.
    unknown: bool,
    /// They also fetch old clips of ours from a clipboard history.
    history: bool,
    /// Writing takes a while, and now and then it fails, or only seems to.
    fails: bool,
    /// Three or four devices. Otherwise two.
    crowd: bool,
}

impl May {
    /// Two copies closer together than this may be ordered either way, because
    /// greetings take a few round trips. When clocks are wrong too, a copy made
    /// while another is stuck on its way is ordered by the wrong clocks, and a
    /// connection may be stuck for 2 s before it is given up.
    fn close(self) -> Duration {
        ms(if self.skew && self.cuts { 2500 } else { 400 })
    }

    fn from_env() -> Self {
        let Ok(s) = std::env::var("CLIPSYNC_SIM_WITH") else {
            return Self {
                cuts: true,
                skew: true,
                large: true,
                private: true,
                pauses: true,
                restarts: true,
                slow: true,
                unknown: true,
                history: true,
                fails: true,
                crowd: true,
            };
        };
        let has = |w: &str| s.split(',').any(|x| x == w);
        Self {
            cuts: has("cuts"),
            skew: has("skew"),
            large: has("large"),
            private: has("private"),
            pauses: has("pauses"),
            restarts: has("restarts"),
            slow: has("slow"),
            unknown: has("unknown"),
            history: has("history"),
            fails: has("fails"),
            crowd: has("crowd"),
        }
    }
}

/// Prints what happens when `CLIPSYNC_SIM_TRACE` is set. Use it with one seed.
fn trace(what: impl FnOnce() -> String) {
    thread_local!(static START: Instant = Instant::now());
    if std::env::var_os("CLIPSYNC_SIM_TRACE").is_some() {
        println!("{:>10.3?} {}", START.with(|s| s.elapsed()), what());
    }
}

/// Many stories at once, each on a thread and a paused clock of its own.
#[test]
fn random_people_and_networks() {
    let number = |name: &str| std::env::var(name).ok().and_then(|s| s.parse::<u64>().ok());
    let may = May::from_env();
    let first = seed();
    let (count, limit) = (
        number("CLIPSYNC_SIMS").unwrap_or(60),
        secs(number("CLIPSYNC_SIM_SECS").unwrap_or(20)),
    );
    let begun = std::time::Instant::now();
    let (at, done) = (AtomicU64::new(0), AtomicU64::new(0));
    let failed = Mutex::new(BTreeMap::new());
    let running = Mutex::new(BTreeMap::new());
    std::thread::scope(|s| {
        // Devices that answer each other for ever leave the clock standing.
        s.spawn(|| {
            std::thread::sleep(ms(500));
            while !running.lock().unwrap().is_empty() {
                for (seed, since) in running.lock().unwrap().iter() {
                    let since: &std::time::Instant = since;
                    if since.elapsed() > secs(60) {
                        println!("seed {seed} never ends");
                        std::process::exit(1);
                    }
                }
                std::thread::sleep(ms(500));
            }
        });
        for _ in 0..4 {
            s.spawn(|| {
                while begun.elapsed() < limit {
                    let i = at.fetch_add(1, Relaxed);
                    if i >= count {
                        return;
                    }
                    let seed = first.wrapping_add(i);
                    let rt = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .start_paused(true)
                        .build()
                        .unwrap();
                    running
                        .lock()
                        .unwrap()
                        .insert(seed, std::time::Instant::now());
                    let wrong = rt.block_on(story(seed, may));
                    rt.shutdown_background();
                    running.lock().unwrap().remove(&seed);
                    done.fetch_add(1, Relaxed);
                    if !wrong.is_empty() {
                        failed.lock().unwrap().insert(seed, wrong);
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap();
    println!(
        "{} stories with {may:?}, {} went wrong",
        done.into_inner(),
        failed.len()
    );
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    for w in failed.values() {
        let of: HashSet<_> = w.iter().map(|w| w.split(':').next().unwrap()).collect();
        for k in of {
            *kinds.entry(k).or_default() += 1;
        }
    }
    println!("by kind: {kinds:?}");
    for (seed, w) in failed.iter().take(12) {
        println!("seed {seed}: {w:#?}");
    }
    assert!(failed.is_empty());
}
