//! Clips between several devices, and one that is too old to come by itself.

use crate::{lab::*, report::Report};
use clipsync_core::control::{Fake, Reply, Request};
use std::{collections::HashSet, time::Instant};

/// Takes over five minutes, so only a long run has it.
pub fn a_clip_too_old_to_come_by_itself(r: &mut Report) {
    if loop_length() < secs(360) {
        return;
    }
    let (a, b) = (Daemon::start("alpha"), Daemon::start("beta"));
    pair(&a, &b);
    let b = b.kill();
    let c = a.copy_text("an old one");
    std::thread::sleep(secs(302));
    let b = b.start();
    meet(&[&a, &b]);
    b.until("it is told about the old clip", secs(2), |s| {
        s.device("alpha")?.has_older_clip.then_some(())
    });
    std::thread::sleep(ms(500));
    assert_eq!(b.times_written(&c), 0);
    let said = cli(&b.dir, &["status"], "");
    assert!(said.out.contains("clipsync fetch"), "{said:?}");
    let said = cli(&b.dir, &["fetch", "alpha"], "");
    let want = "Got it from alpha. It is on this device's clipboard.\n";
    assert_eq!(
        (said.code, said.out.as_str()),
        (Some(0), want),
        "{}",
        said.err
    );
    b.receives(&c, secs(1));
    r.passed("a clip over five minutes old comes when asked for, and only then");
}

fn loop_length() -> std::time::Duration {
    let given = std::env::var("CLIPSYNC_LOOP_SECS").ok();
    secs(given.map_or(20, |s| s.parse().expect("a number of seconds")))
}

/// Copies at random on three devices. Most copies are given time to arrive,
/// and must then arrive exactly once everywhere. Now and then several happen
/// at the same moment. Then all three must agree on one, which arrives once.
pub fn three_devices(r: &mut Report) {
    let length = loop_length();
    let all = ["alpha", "beta", "gamma"].map(Daemon::start);
    let [a, b, c] = &all;
    pair(a, b);
    pair(a, c);
    meet(&[a, b, c]);
    let mut dice = Dice::new("three-devices");
    let start = Instant::now();
    let mut settled = Vec::new();
    let (mut clips, mut bursts) = (0u64, 0);
    let mut slowest: f64 = 0.0;
    while start.elapsed() < length {
        let burst = if dice.below(6) == 0 {
            2 + dice.below(3)
        } else {
            1
        };
        let mut copied = Vec::new();
        for _ in 0..burst {
            clips += 1;
            let who = dice.below(3) as usize;
            let what = match dice.below(20) {
                0 => {
                    let bytes = (300 << 10) + dice.below(700 << 10) as usize;
                    Fake::CopyNoise {
                        png: true,
                        bytes,
                        seed: clips,
                    }
                }
                1 | 2 => {
                    let bytes = 1000 + dice.below(200 << 10) as usize;
                    Fake::CopyNoise {
                        png: false,
                        bytes,
                        seed: clips,
                    }
                }
                _ => Fake::CopyText(format!("clip {clips}")),
            };
            copied.push((who, all[who].copy(what)));
            if burst > 1 {
                std::thread::sleep(ms(dice.below(30)));
            }
        }
        let (who, winner) = if burst == 1 {
            copied.remove(0)
        } else {
            bursts += 1;
            agree(&all, copied)
        };
        for (_, d) in all.iter().enumerate().filter(|(i, _)| *i != who) {
            let at = d.receives(&winner, secs(5));
            if burst == 1 {
                slowest = slowest.max(between(winner.at, at));
            }
        }
        settled.push((who, winner));
        std::thread::sleep(ms(dice.below(150)));
    }

    // And then silence.
    std::thread::sleep(ms(500));
    let events = |d: &Daemon| d.look(|s| s.stages.values().map(Vec::len).sum::<usize>());
    let before = all.each_ref().map(events);
    std::thread::sleep(secs(3));
    assert_eq!(
        all.each_ref().map(events),
        before,
        "something is still going round"
    );

    for (i, d) in all.iter().enumerate() {
        assert_eq!(d.look(|s| s.missed), 0);
        for (_, clip) in settled.iter().filter(|(who, _)| *who != i) {
            assert_eq!(d.times_written(clip), 1, "{}: {:?}", d.name, clip.id);
        }
        // What the clipboard itself saw. It keeps the last 10,000.
        let Reply::Writes(ids) = d.ask(Request::Fake(Fake::Writes)) else {
            panic!()
        };
        assert_eq!(
            ids.iter().collect::<HashSet<_>>().len(),
            ids.len(),
            "{}: twice",
            d.name
        );
        assert_eq!(ids.len(), d.look(Story::writes).min(10_000));
        assert_eq!(d.contents(), a.contents());
    }
    r.info("random copies on three devices", clips as f64, "clips");
    r.info("of which moments with several copies", bursts as f64, "");
    r.info("for", length.as_secs_f64(), "s");
    r.info("slowest delivery", slowest, "ms");
    r.passed("each clip arrived once on each device, then silence");
}

/// Waits until everyone has the same clip, and says which it was.
fn agree(all: &[Daemon; 3], mut copied: Vec<(usize, Copied)>) -> (usize, Copied) {
    let start = Instant::now();
    loop {
        let has = all.each_ref().map(|d| d.contents().digest);
        let winner = copied
            .iter()
            .position(|(_, c)| has.iter().all(|h| *h == c.digest));
        if let Some(i) = winner {
            return copied.swap_remove(i);
        }
        assert!(start.elapsed() < secs(5), "they do not agree");
        std::thread::sleep(ms(2));
    }
}
