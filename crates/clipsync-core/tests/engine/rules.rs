//! The rules alone, without connections or delays, against what is known to be
//! true. A story takes microseconds, so there can be thousands of them.

use crate::*;
use clipsync_clipboard::{ClipId, Generation};
use clipsync_core::clip::{Place, SyncState, Verdict};

const HOUR: u64 = 3_600_000;
const YEAR: u64 = 365 * 24 * HOUR;

struct Person {
    rules: SyncState,
    /// How wrong the ordinary clock is, and where the boot clock began.
    skew: i64,
    booted: u64,
    left: bool,
    generation: u64,
    /// Which copy is on the clipboard, and its marker if it came from elsewhere.
    shows: Option<(usize, Option<ClipId>)>,
    /// What it shows is the user's own copy from before a restart. Nobody knows
    /// how old that is, so it counts as new and stays.
    keeps: bool,
}

impl Person {
    fn clocks(&self, t: u64) -> (u64, u64) {
        (
            self.booted + t,
            (1_790_000_000_000 + t).saturating_add_signed(self.skew),
        )
    }
    fn next_generation(&mut self) -> Generation {
        self.generation += 1;
        Generation(self.generation)
    }
    fn copies(&mut self, k: usize, t: u64) {
        let ((now, wall), g) = (self.clocks(t), self.next_generation());
        let id = self.rules.notice(Some(g), wall, now, now);
        let data = ClipData::text(k.to_string());
        self.rules
            .read(id, data, now, Some(now))
            .expect("copied by hand");
        (self.shows, self.keeps) = (Some((k, None)), false);
    }
    fn restarts(&mut self, id: DeviceId, t: u64) {
        let (now, wall) = self.clocks(t);
        let known = self.rules.to_remember(wall, now);
        self.rules = SyncState::new(id);
        self.rules.recall(known);
        let own = self.shows.and_then(|s| s.1);
        self.keeps = self.shows.is_some() && own.is_none();
        self.rules.found(
            Generation(self.generation),
            own,
            self.shows.is_none(),
            wall,
            now,
        );
    }
}

/// Both tell each other everything. Fails if a copy replaces a later one.
fn meet(all: &mut [Person], i: usize, j: usize, t: u64) -> Result<(), String> {
    for (from, to) in [(i, j), (j, i), (i, j), (j, i)] {
        let (now, wall) = all[from].clocks(t);
        all[from].rules.observe(wall, now, wall);
        let (clock, told) = (all[from].rules.clock_ms(now), all[from].rules.told(now));
        let (now, wall) = all[to].clocks(t);
        all[to].rules.observe(clock, now, wall);
        if let Some(told) = told {
            all[to].rules.heard(&told, now);
        }
    }
    for (from, to) in [(i, j), (j, i)] {
        let current = all[from].rules.current.clone();
        let Some(c) = current.filter(|c| c.place == Place::OnClipboard) else {
            continue;
        };
        let Some(clip) = c.clip.clone() else { continue };
        let age = c.age_ms(all[from].clocks(t).0);
        let (to_now, _) = all[to].clocks(t);
        let p = &mut all[to];
        if p.rules
            .current
            .as_ref()
            .is_some_and(|theirs| theirs.rank() >= c.rank())
        {
            continue;
        }
        if p.rules
            .accept(clip.meta.clone(), clip.data.clone(), to_now, age)
            == Verdict::Take
        {
            let k = clip.data.as_text().unwrap().parse().unwrap();
            if let Some((old, _)) = p.shows.filter(|(old, _)| *old > k) {
                return Err(format!(
                    "at {t} ms copy {k} from {from} replaced {old} on {to}"
                ));
            }
            p.rules.begin_write(&c.id).expect("wanted");
            let g = p.next_generation();
            p.rules.written(c.id, g, to_now);
            (p.shows, p.keeps) = (Some((k, Some(c.id))), false);
        }
    }
    Ok(())
}

fn story(seed: u64, skews: &[u64], restarts: bool, leave: bool) -> Result<(), String> {
    let mut next = noise(seed.wrapping_add(1).wrapping_mul(0xd134_2543_de82_ef95));
    for _ in 0..8 {
        next();
    }
    let n = 2 + (next() % 3) as usize;
    let id = |i: usize| DeviceId([i as u8 + 1; 32]);
    let wrong = |next: &mut dyn FnMut() -> u64| {
        let most = skews[(next() % skews.len() as u64) as usize];
        // In whole minutes, see below.
        ((next() % (2 * most + 1)) as i64 - most as i64) / 60_000 * 60_000
    };
    let mut all: Vec<_> = (0..n)
        .map(|i| Person {
            rules: SyncState::new(id(i)),
            skew: wrong(&mut next),
            booted: next() % 1_000_000_000,
            left: false,
            generation: 1,
            shows: None,
            keeps: false,
        })
        .collect();
    for p in &mut all {
        let (now, wall) = p.clocks(0);
        p.rules.found(Generation(1), None, true, wall, now);
    }
    let (mut t, mut copies) = (0, 0);
    for _ in 0..40 {
        t += 200 + next() % 6000;
        let [i, j] = [next(), next()].map(|x| (x % n as u64) as usize);
        let what = next() % 11;
        if all[i].left {
            continue;
        }
        // Somebody sets their clock, right or wrong.
        if what == 10 {
            all[i].skew = wrong(&mut next);
            continue;
        }
        match what {
            0..3 => {
                all[i].copies(copies, t);
                copies += 1;
            }
            8 if restarts => all[i].restarts(id(i), t),
            9 if leave && all.iter().filter(|p| !p.left).count() > 2 => all[i].left = true,
            _ if i != j && !all[j].left => meet(&mut all, i, j, t)?,
            _ => {}
        }
    }
    for (i, j) in (0..3 * n * n).map(|x| (x / n % n, x % n)) {
        if i < j && !all[i].left && !all[j].left {
            t += 300;
            meet(&mut all, i, j, t)?;
        }
    }
    // Who left may have taken the newest along, and who restarts has it to look
    // at but no longer to give.
    let has = |p: &Person| p.shows.map_or(0, |s| s.0 + 1) == copies;
    let gives = |p: &Person| has(p) && p.rules.current.as_ref().is_none_or(|c| c.clip.is_some());
    let here = || all.iter().filter(|p| !p.left);
    if here().any(gives) && !here().all(|p| has(p) || p.keeps) {
        let shows: Vec<_> = all.iter().map(|p| p.shows.map(|s| s.0)).collect();
        return Err(format!("{shows:?} in the end, after {copies} copies"));
    }
    Ok(())
}

/// Clocks that differ by a few seconds are left out. Until two devices have
/// talked, copies made within 5 s of each other can go either way then.
#[test]
fn no_copy_ever_replaces_a_later_one() {
    let first = seed();
    let clocks: [&[u64]; 3] = [&[0], &[0, HOUR, 12 * HOUR], &[0, HOUR, 4 * YEAR, 40 * YEAR]];
    for skews in clocks {
        for (restarts, leave) in [(false, false), (false, true), (true, false), (true, true)] {
            for seed in (0..500).map(|i| first.wrapping_add(i)) {
                if let Err(e) = story(seed, skews, restarts, leave) {
                    panic!("seed {seed}, {skews:?}, restarts {restarts}, leave {leave}: {e}");
                }
            }
        }
    }
}
