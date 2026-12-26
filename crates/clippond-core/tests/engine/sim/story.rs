//! One story from the first meeting to the silence at the end.

use super::{
    HOUR_MS, MAX_DELAY_MS, May,
    clipboard::Watch,
    judge::{honest, judge},
    people::{Copied, Person, copy, doubt, found_again, start},
    trace,
};
use crate::*;
use clippond_core::{
    store::Store,
    testing::{Mode, Shaper},
};
use std::sync::atomic::Ordering::Relaxed;

/// One way between two devices.
pub(super) struct Route {
    pub(super) a: usize,
    pub(super) b: usize,
    shaper: Arc<Shaper>,
    pub(super) broken_since: Option<Instant>,
}

struct Story {
    may: May,
    /// Seeded, and asked in a fixed order, so that a seed always tells the same
    /// story.
    next: Box<dyn FnMut() -> u64>,
    people: Vec<Person>,
    lab: Lab,
    routes: Vec<Route>,
    copies: Vec<Copied>,
    restarts: Vec<(usize, Instant)>,
    wrong: Vec<String>,
}

/// Runs one story and returns everything that went wrong in it.
pub(super) async fn story(seed: u64, may: May) -> Vec<String> {
    let mut s = Story::begin(seed, may).await;
    let end = Instant::now() + secs(20 + (s.next)() % 100);
    while Instant::now() < end {
        s.something_happens().await;
        honest(&s.people, &s.routes, &mut s.wrong);
    }
    s.everything_heals().await;
    for (i, p) in s.people.iter().enumerate() {
        found_again(i, p, &mut s.copies);
    }
    judge(may, &s.people, &s.copies, &s.restarts, &mut s.wrong);
    s.silence_follows().await;
    for p in &s.people {
        p.dev.send(Command::Shutdown);
        let _ = timeout(secs(2), p.dev.engine.stopped()).await;
    }
    s.wrong.sort();
    s.wrong.dedup();
    s.wrong
}

impl Story {
    async fn begin(seed: u64, may: May) -> Self {
        // Neighbouring seeds should not begin alike.
        let mut next = noise(seed.wrapping_add(1).wrapping_mul(0xd134_2543_de82_ef95));
        for _ in 0..8 {
            next();
        }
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

        let mut routes = Vec::new();
        for a in 0..n {
            for b in a + 1..n {
                for k in 0..lab.ips[a].len() {
                    let r = lab.net.route(&lab.ips[a][k], &lab.ips[b][k]);
                    r.set_delay(ms(next() % (MAX_DELAY_MS + 1)));
                    routes.push(Route {
                        a,
                        b,
                        shaper: r,
                        broken_since: None,
                    });
                }
            }
        }

        Self {
            may,
            next: Box::new(next),
            people,
            lab,
            routes,
            copies: Vec::new(),
            restarts: Vec::new(),
            wrong: Vec::new(),
        }
    }

    async fn something_happens(&mut self) {
        let next = &mut self.next;
        // Often quickly, so that things happen during other things.
        let wait = match next() % 4 {
            0 => next() % 5,
            1 => next() % 100,
            2 => next() % 1000,
            _ => next() % 6000,
        };
        sleep(ms(wait)).await;
        let who = (next() % self.people.len() as u64) as usize;
        let may = self.may;
        match next() % 100 {
            0..45 => self.copy(who),
            45..80 if may.cuts => self.change_a_route(),
            80..90 if may.pauses => self.pause_or_go_on(who).await,
            90..94 if may.restarts => self.restart(who).await,
            94..97 if may.cuts => self.people[who].dev.send(Command::NetworkChanged),
            97..100 if may.slow => {
                trace(|| format!("{who} has nobody looking at the clipboard"));
                self.people[who].watch.clip.hold_reports();
                // Longer, and it can't be said which of two copies was first.
                self.people[who].watch.look_soon(&[300]);
            }
            _ => {}
        }
    }

    fn copy(&mut self, who: usize) {
        let p = &self.people[who];
        // Until it has looked, it can't tell when this was made.
        let unwatched = p.paused || p.is_starting();
        let (copies, next) = (&mut self.copies, &mut self.next);
        copy(self.may, who, &p.watch, unwatched, copies, next);
    }

    fn change_a_route(&mut self) {
        let next = &mut self.next;
        let at = (next() % self.routes.len() as u64) as usize;
        let r = &mut self.routes[at];
        let mode = match next() % 6 {
            0 => Mode::Down,
            1 => Mode::Dropping,
            2 => Mode::Frozen,
            3 => {
                trace(|| format!("route {at} between {} and {} is cut once", r.a, r.b));
                return r.shaper.cut();
            }
            _ => Mode::Open,
        };
        trace(|| format!("route {at} between {} and {} is {mode:?}", r.a, r.b));
        r.shaper.set_mode(mode);
        r.broken_since = if mode == Mode::Open {
            None
        } else {
            r.broken_since.or(Some(Instant::now()))
        };
    }

    async fn pause_or_go_on(&mut self, who: usize) {
        let p = &mut self.people[who];
        p.paused = !p.paused;
        trace(|| format!("{who} paused: {}", p.paused));
        p.dev.send(Command::SetPaused { paused: p.paused });
        if p.paused {
            p.stops_looking(who, &mut self.copies);
        }
        sleep(ms(1)).await;
    }

    /// People go on copying meanwhile, here and elsewhere.
    async fn restart(&mut self, who: usize) {
        let old = self.people.remove(who);
        let crashes = (self.next)().is_multiple_of(2);
        trace(|| format!("{who} {}", if crashes { "crashes" } else { "restarts" }));
        let (watch, life, skew) = self.stop(who, old, crashes).await;
        for _ in 0..(self.next)() % 4 {
            sleep(ms((self.next)() % 1500)).await;
            if (self.next)().is_multiple_of(2) {
                let (copies, next) = (&mut self.copies, &mut self.next);
                copy(self.may, who, &watch, true, copies, next);
            } else {
                let i = ((self.next)() % self.people.len() as u64) as usize;
                let p = &self.people[i];
                let by = if i < who { i } else { i + 1 };
                let unwatched = p.paused || p.is_starting();
                let (copies, next) = (&mut self.copies, &mut self.next);
                copy(self.may, by, &p.watch, unwatched, copies, next);
            }
        }
        sleep(ms((self.next)() % 1000)).await;
        self.restarts.push((who, Instant::now()));
        let person = start(self.may, &self.lab, who, watch, life + 1, skew).await;
        self.people.insert(who, person);
    }

    /// A crash says no goodbye and leaves on the disk what was there. An engine
    /// can't be killed here, so that is put back later.
    async fn stop(&mut self, who: usize, old: Person, crashes: bool) -> (Watch, u32, i64) {
        let file = self.lab.path(who).join("last-clip.json");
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
        doubt(who, &watch, &mut self.copies);
        watch.looked.store(false, Relaxed);
        // Nor does the old engine look any more.
        watch.waits.fetch_add(1, Relaxed);
        (watch, life, skew)
    }

    async fn everything_heals(&mut self) {
        trace(|| "healing".into());
        for r in &self.routes {
            r.shaper.set_mode(Mode::Open);
        }
        for p in &mut self.people {
            p.paused = false;
            p.dev.send(Command::SetPaused { paused: false });
            p.watch.fails.store(false, Relaxed);
        }
        // What could not be written is offered again with the next greeting.
        if self.people.iter().any(|p| p.watch.failed.load(Relaxed) > 0) {
            sleep(secs(5)).await;
            for r in &self.routes {
                r.shaper.cut();
            }
        }
        let healed = Instant::now();
        let all_connected = |people: &[Person]| {
            people.iter().all(|p| {
                let v = p.dev.view();
                v.devices.len() == people.len() - 1
                    && v.devices.iter().all(|d| d.state == DeviceState::Connected)
            })
        };
        while !all_connected(&self.people) && healed.elapsed() < secs(15) {
            sleep(ms(20)).await;
        }
        if !all_connected(&self.people) {
            self.wrong
                .push("connect: not all connected 15 s after healing".into());
        }
        // A spare connection may come 30 s later, and compares clips once more.
        sleep(secs(45)).await;
    }

    async fn silence_follows(&mut self) {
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
        let before = writes(&self.people);
        let mut events: Vec<_> = self.people.iter().map(|p| p.dev.engine.events()).collect();
        let dialled = dials(&self.people);
        sleep(secs(120)).await;
        if writes(&self.people) != before {
            self.wrong
                .push("quiet-writes: clips still arrive long after the last copy".into());
        }
        if dials(&self.people) != dialled {
            self.wrong
                .push("quiet-dials: still connecting, though all are connected".into());
        }
        for e in &mut events {
            while let Ok(e) = e.try_recv() {
                self.wrong.push(match e {
                    Event::Trace { stage, .. } => format!("quiet-traffic: {stage:?}"),
                    Event::DeviceState { state, .. } => format!("quiet-state: {state:?}"),
                });
            }
        }
    }
}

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
