//! One story from the first meeting to the silence at the end.

use super::{
    HOUR_MS, MAX_DELAY_MS, May,
    clipboard::Watch,
    judge::{honest, judge},
    people::{Copied, Person, copy, doubt, found_again, start},
    trace,
};
use crate::*;
use clipsync_core::{store::Store, testing::Mode};
use std::sync::atomic::Ordering::Relaxed;

pub(super) type Route = (
    usize,
    usize,
    Arc<clipsync_core::testing::Shaper>,
    Option<Instant>,
);

/// Gives the devices IDs in rising order, so that a seed always has the same
/// device settling duplicates.
fn in_order(lab: &mut Lab) {
    let mut keys: Vec<_> = (0..lab.names.len())
        .map(|i| {
            (
                lab.ids[i],
                std::fs::read(lab.path(i).join("device.key")).unwrap(),
            )
        })
        .collect();
    keys.sort_by_key(|(id, _)| *id);
    for (i, (_, key)) in keys.iter().enumerate() {
        std::fs::write(lab.path(i).join("device.key"), key).unwrap();
        let _ = std::fs::remove_file(lab.path(i).join("devices.json"));
        Store::open(&lab.path(i)).unwrap();
    }
    let dirs: Vec<_> = (0..keys.len()).map(|i| lab.path(i)).collect();
    let profiles: Vec<_> = (0..keys.len())
        .map(|i| {
            (
                dirs[i].as_path(),
                lab.names[i].as_str(),
                addrs(&lab.ips[i], PORT),
            )
        })
        .collect();
    let ids = introduce(&profiles).unwrap();
    assert!(ids.is_sorted());
    lab.ids = ids;
}

/// Runs one story and returns everything that went wrong in it.
pub(super) async fn story(seed: u64, may: May) -> Vec<String> {
    // Neighbouring seeds should not begin alike.
    let mut next = noise(seed.wrapping_add(1).wrapping_mul(0xd134_2543_de82_ef95));
    for _ in 0..8 {
        next();
    }
    let mut wrong = Vec::new();
    let n = if may.crowd {
        2 + (next() % 3) as usize
    } else {
        2
    };
    let vpn = next().is_multiple_of(2);
    let mut lab = Lab::new(&["alpha", "beta", "gamma", "delta"][..n], vpn);
    in_order(&mut lab);
    let mut people = Vec::new();
    for i in 0..n {
        // One clock in four is wrong by years, which is rare but does happen.
        let most: i64 = match next() % 4 {
            _ if !may.skew => 0,
            0 => 40 * 365 * 24 * HOUR_MS,
            _ => HOUR_MS,
        };
        let skew = (next() % (2 * most as u64 + 1)) as i64 - most;
        let watch = Watch::new(next(), may);
        trace(|| format!("{i} has a clock {skew} ms wrong"));
        people.push(start(may, &lab, i, watch, 0, skew).await);
    }
    meet(&people.iter().map(|p| &p.dev).collect::<Vec<_>>()).await;

    // Every route, by the two devices it joins, and since when it is broken.
    let mut routes = Vec::new();
    for a in 0..n {
        for b in a + 1..n {
            for k in 0..lab.ips[a].len() {
                let r = lab.net.route(&lab.ips[a][k], &lab.ips[b][k]);
                r.set_delay(ms(next() % (MAX_DELAY_MS + 1)));
                routes.push((a, b, r, None::<Instant>));
            }
        }
    }

    let mut copies: Vec<Copied> = Vec::new();
    let mut restarts: Vec<(usize, Instant)> = Vec::new();
    let end = Instant::now() + secs(20 + next() % 100);
    while Instant::now() < end {
        // Often quickly, so that things happen during other things.
        let wait = match next() % 4 {
            0 => next() % 5,
            1 => next() % 100,
            2 => next() % 1000,
            _ => next() % 6000,
        };
        sleep(ms(wait)).await;
        let who = (next() % n as u64) as usize;
        match next() % 100 {
            0..45 => {
                let p = &people[who];
                // Until it has looked, it can't tell when this was made.
                let unwatched = p.paused || p.is_starting();
                copy(may, who, &p.watch, unwatched, &mut copies, &mut next);
            }
            45..80 if may.cuts => {
                let at = (next() % routes.len() as u64) as usize;
                let r = &mut routes[at];
                let mode = match next() % 6 {
                    0 => Mode::Down,
                    1 => Mode::Dropping,
                    2 => Mode::Frozen,
                    3 => {
                        trace(|| format!("route {at} between {} and {} is cut once", r.0, r.1));
                        r.2.cut();
                        continue;
                    }
                    _ => Mode::Open,
                };
                trace(|| format!("route {at} between {} and {} is {mode:?}", r.0, r.1));
                r.2.set_mode(mode);
                r.3 = if mode == Mode::Open {
                    None
                } else {
                    r.3.or(Some(Instant::now()))
                };
            }
            80..90 if may.pauses => {
                let p = &mut people[who];
                p.paused = !p.paused;
                trace(|| format!("{who} paused: {}", p.paused));
                p.dev.send(Command::SetPaused { paused: p.paused });
                if p.paused {
                    p.stops_looking(who, &mut copies);
                }
                sleep(ms(1)).await;
            }
            90..94 if may.restarts => {
                let old = people.remove(who);
                let crashes = next().is_multiple_of(2);
                trace(|| format!("{who} {}", if crashes { "crashes" } else { "restarts" }));
                // A crash says no goodbye and leaves on the disk what was there.
                // An engine can't be killed here, so that is put back later.
                let file = lab.path(who).join("last-clip.json");
                let before = std::fs::read(&file).ok().filter(|_| crashes);
                if crashes {
                    old.dev.host.power_off();
                }
                old.dev.send(Command::Shutdown);
                let _ = timeout(secs(2), old.dev.engine.stopped()).await;
                old.dev.host.power_off();
                match before {
                    Some(b) => std::fs::write(&file, b).unwrap(),
                    None if crashes => _ = std::fs::remove_file(&file),
                    None => {}
                }
                let Person {
                    watch, life, skew, ..
                } = old;
                doubt(who, &watch, &mut copies);
                watch.looked.store(false, Relaxed);
                // Nor does the old engine look any more.
                watch.waits.fetch_add(1, Relaxed);
                // People go on copying, here and elsewhere.
                for _ in 0..next() % 4 {
                    sleep(ms(next() % 1500)).await;
                    if next().is_multiple_of(2) {
                        copy(may, who, &watch, true, &mut copies, &mut next);
                    } else {
                        let i = (next() % (n as u64 - 1)) as usize;
                        let p = &people[i];
                        let by = if i < who { i } else { i + 1 };
                        let unwatched = p.paused || p.is_starting();
                        copy(may, by, &p.watch, unwatched, &mut copies, &mut next);
                    }
                }
                sleep(ms(next() % 1000)).await;
                restarts.push((who, Instant::now()));
                people.insert(who, start(may, &lab, who, watch, life + 1, skew).await);
            }
            94..97 if may.cuts => people[who].dev.send(Command::NetworkChanged),
            97..100 if may.slow => {
                trace(|| format!("{who} has nobody looking at the clipboard"));
                people[who].watch.clip.hold_reports();
                // Longer, and it can't be said which of two copies was first.
                people[who].watch.look_soon(&[300]);
            }
            _ => {}
        }
        honest(&people, &routes, &mut wrong);
    }

    // Everything heals.
    trace(|| "healing".into());
    for (.., r, _) in &routes {
        r.set_mode(Mode::Open);
    }
    for p in &mut people {
        p.paused = false;
        p.dev.send(Command::SetPaused { paused: false });
        p.watch.fails.store(false, Relaxed);
    }
    // What could not be written is offered again with the next greeting.
    if people.iter().any(|p| p.watch.failed.load(Relaxed) > 0) {
        sleep(secs(5)).await;
        for (.., r, _) in &routes {
            r.cut();
        }
    }
    let healed = Instant::now();
    let all_connected = |people: &[Person]| {
        people.iter().all(|p| {
            let v = p.dev.view();
            v.devices.len() == n - 1 && v.devices.iter().all(|d| d.state == DeviceState::Connected)
        })
    };
    while !all_connected(&people) && healed.elapsed() < secs(15) {
        sleep(ms(20)).await;
    }
    if !all_connected(&people) {
        wrong.push("connect: not all connected 15 s after healing".into());
    }
    // A spare connection may come 30 s later, and compares clips once more.
    sleep(secs(45)).await;

    for (i, p) in people.iter().enumerate() {
        found_again(i, p, &mut copies);
    }
    judge(may, &people, &copies, &restarts, &mut wrong);

    // And then silence.
    let writes = |people: &[Person]| -> Vec<_> {
        people
            .iter()
            .map(|p| p.watch.log.lock().unwrap().len())
            .collect()
    };
    let dials = |people: &[Person]| {
        people
            .iter()
            .map(|p| p.dev.host.dials())
            .collect::<Vec<_>>()
    };
    let before = writes(&people);
    let mut events: Vec<_> = people.iter().map(|p| p.dev.engine.events()).collect();
    let dialled = dials(&people);
    sleep(secs(120)).await;
    if writes(&people) != before {
        wrong.push("quiet-writes: clips still arrive long after the last copy".into());
    }
    if dials(&people) != dialled {
        wrong.push("quiet-dials: still connecting, though all are connected".into());
    }
    for e in &mut events {
        while let Ok(e) = e.try_recv() {
            wrong.push(match e {
                Event::Trace { stage, .. } => format!("quiet-traffic: {stage:?}"),
                Event::DeviceState { state, .. } => format!("quiet-state: {state:?}"),
            });
        }
    }
    for p in &people {
        p.dev.send(Command::Shutdown);
        let _ = timeout(secs(2), p.dev.engine.stopped()).await;
    }
    wrong.sort();
    wrong.dedup();
    wrong
}
