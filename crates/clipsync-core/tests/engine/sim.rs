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

use crate::*;
use clipsync_clipboard::fake::Behaviour;
use clipsync_clipboard::{
    Access, Activity, ClipId, Event as Seen, EventSink, Flags, Format, Generation, Limits,
    ReadError, Snapshot, WriteError, WriteOutcome,
};
use clipsync_core::{store::Store, testing::Mode};
use std::{
    collections::{BTreeMap, HashSet},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
};

const HOUR_MS: i64 = 3_600_000;
/// The longest one-way delay.
const MAX_DELAY_MS: u64 = 20;

impl May {
    /// Two copies closer together than this may be ordered either way, because
    /// greetings take a few round trips. When clocks are wrong too, a copy made
    /// while another is stuck on its way is ordered by the wrong clocks, and a
    /// connection may be stuck for 2 s before it is given up.
    fn close(self) -> Duration {
        ms(if self.skew && self.cuts { 2500 } else { 400 })
    }
}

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

/// One thing somebody copied.
struct Copied {
    at: Instant,
    by: usize,
    /// A secret, or made while sharing was paused.
    stays: bool,
    /// On its own device it is as good as copied at this moment, and nothing
    /// older may replace it.
    ///
    /// That is `at` for a secret. What the engine finds on the clipboard after a
    /// pause or a restart could be from any time since it last looked. Rather
    /// than guess, it protects the user's own copy, so that counts from then.
    held_from: Option<Instant>,
    /// An old clip of ours, from a clipboard history.
    fetched: bool,
    /// Such a one that the engine saw only at its first look. It can't tell it
    /// from what was there all along, so it protects nothing.
    in_doubt: bool,
}

/// How long the clipboard takes to say what is on it, at most, in milliseconds.
/// Mostly as long as a program takes to start.
const STARTING: &[u64] = &[50, 400, 400, 3000];

/// The engine heard what is on the clipboard, at a start or after a pause.
struct Look {
    at: Instant,
    copy: Option<usize>,
    /// How many copies there were when it last looked, all of which it knew.
    known: usize,
    /// When it last wrote something.
    wrote: Option<Instant>,
    life: u32,
}

/// What `who` copied and still had when the engine looked counts from then.
///
/// But a fetched clip has our marker. At the first look after a start, that is one
/// the engine remembers with the time it had, or it is in doubt.
fn found_again(who: usize, p: &Person, copies: &mut [Copied]) {
    let mut before = None;
    let mut lives = HashSet::new();
    for l in p.watch.looks.lock().unwrap().iter() {
        let first = lives.insert(l.life);
        let Some(k) = l.copy else { continue };
        if before.replace((l.life, k)) == Some((l.life, k)) {
            continue;
        }
        let c = &mut copies[k];
        let remembered = first && c.fetched;
        if c.by == who
            && !remembered
            && !c.in_doubt
            && k >= l.known
            && l.wrote.is_none_or(|w| w < c.at)
        {
            c.held_from = Some(l.at);
        }
    }
}

/// What outlives the engine.
#[derive(Clone)]
struct Watch {
    clip: FakeClipboard,
    log: Arc<Mutex<Vec<Wrote>>>,
    looks: Arc<Mutex<Vec<Look>>>,
    /// See `Look::known`.
    known: Arc<AtomicUsize>,
    /// The engine has heard what is there since it started.
    looked: Arc<AtomicBool>,
    /// When its person last copied something.
    copied: Arc<Mutex<Instant>>,
    dice: Arc<Mutex<u64>>,
    /// Counts the waits, so that none ends another.
    waits: Arc<AtomicU64>,
    /// Which copy it is, if something is there that has no number.
    unknown: Arc<Mutex<Option<(Generation, usize)>>>,
    /// The marker that the engine last heard of.
    marker: Arc<Mutex<Option<ClipId>>>,
    /// Writes that seemed to fail, and that the engine has not seen since.
    unheard: Arc<Mutex<HashSet<ClipId>>>,
    /// Writes may go wrong at the moment.
    fails: Arc<AtomicBool>,
    /// How many did.
    failed: Arc<AtomicUsize>,
}

/// What becomes of a write.
#[derive(PartialEq)]
enum Fate {
    Works,
    Fails,
    /// It works, but the engine is told that it failed.
    Unheard,
}

impl Watch {
    fn new(seed: u64, may: May) -> Self {
        let clip = FakeClipboard::new();
        if may.slow {
            clip.be_slow();
        }
        Self {
            clip,
            log: Arc::default(),
            looks: Arc::default(),
            known: Arc::default(),
            looked: Arc::default(),
            copied: Arc::new(Mutex::new(Instant::now())),
            dice: Arc::new(Mutex::new(seed)),
            waits: Arc::default(),
            unknown: Arc::default(),
            marker: Arc::default(),
            unheard: Arc::default(),
            fails: Arc::new(AtomicBool::new(may.fails)),
            failed: Arc::default(),
        }
    }

    fn roll(&self) -> u64 {
        let mut d = self.dice.lock().unwrap();
        *d = noise(*d)();
        *d
    }

    fn fate(&self) -> Fate {
        match self.roll() % 16 {
            _ if !self.fails.load(Relaxed) => Fate::Works,
            0 => Fate::Fails,
            1 => Fate::Unheard,
            _ => Fate::Works,
        }
    }

    /// Which copy is on the clipboard.
    fn there(&self) -> Option<usize> {
        let unknown = *self.unknown.lock().unwrap();
        let unknown = unknown.filter(|(g, _)| *g == self.clip.generation());
        number_of(&self.clip.contents()).or(unknown.map(|(_, k)| k))
    }

    fn engine_sees(&self, marker: Option<ClipId>) {
        *self.marker.lock().unwrap() = marker;
        if let Some(id) = marker {
            self.unheard.lock().unwrap().remove(&id);
        }
    }

    /// An old clip of ours that a clipboard history could bring back, and that
    /// the engine could tell from what it knows.
    fn fetchable(&self, pick: u64) -> Option<ClipId> {
        if !self.looked.load(Relaxed) {
            return None;
        }
        let (now, unheard) = (*self.marker.lock().unwrap(), self.unheard.lock().unwrap());
        let mut ids: Vec<_> = self.log.lock().unwrap().iter().map(|w| w.id).collect();
        ids.retain(|id| Some(*id) != now && !unheard.contains(id));
        (!ids.is_empty()).then(|| ids[(pick % ids.len() as u64) as usize])
    }

    /// It will look, but not yet.
    fn look_soon(&self, within: &[u64]) {
        let most = within[(self.roll() % within.len() as u64) as usize];
        let wait = self.roll() % most;
        let turn = self.waits.fetch_add(1, Relaxed) + 1;
        let me = self.clone();
        tokio::spawn(async move {
            sleep(ms(wait)).await;
            if me.waits.load(Relaxed) == turn {
                me.clip.report();
            }
        });
    }
}

struct Wrote {
    at: Instant,
    id: ClipId,
    copy: usize,
    /// How many times the device had started.
    life: u32,
}

/// The fake clipboard, with a note of when the engine wrote what.
struct Watched {
    watch: Watch,
    /// If its lines may break.
    host: Option<Arc<MemHost>>,
    life: u32,
    who: usize,
}

/// Which copy this content is. Every copy carries its number.
fn number_of(d: &ClipData) -> Option<usize> {
    if let Some(t) = d.as_text() {
        return t.split_whitespace().next()?.parse().ok();
    }
    let p = d.get(Format::Png)?;
    Some(u64::from_be_bytes(p[24..32].try_into().ok()?) as usize)
}

fn image(n: usize, len: usize) -> ClipData {
    let mut b = png(len, n as u64 + 1).to_vec();
    b[24..32].copy_from_slice(&(n as u64).to_be_bytes());
    ClipData::png(b)
}

impl Clipboard for Watched {
    fn subscribe(&self, sink: EventSink) {
        let (watch, who, life) = (self.watch.clone(), self.who, self.life);
        watch.looked.store(false, Relaxed);
        watch.known.store(0, Relaxed);
        self.watch.clip.subscribe(Box::new(move |e| {
            if let Seen::Changed(s) | Seen::Current(s) = &e {
                watch.engine_sees(s.own_clip);
            }
            let e = match e {
                Seen::Changed(s) if s.own_clip.is_none() => {
                    // Seen late, but not made late.
                    let age_at_most = watch.copied.lock().unwrap().elapsed();
                    Seen::Changed(Snapshot { age_at_most, ..s })
                }
                Seen::Current(_) => {
                    let copy = watch.there();
                    trace(|| format!("{who} finds copy {copy:?}"));
                    watch.looks.lock().unwrap().push(Look {
                        at: Instant::now(),
                        copy,
                        known: watch.known.load(Relaxed),
                        wrote: watch.log.lock().unwrap().last().map(|w| w.at),
                        life,
                    });
                    watch.looked.store(true, Relaxed);
                    e
                }
                _ => e,
            };
            sink(e);
        }));
        self.watch.look_soon(STARTING);
    }
    fn access(&self) -> Access {
        self.watch.clip.access()
    }
    fn read(&self, at: Generation, want: &[Format], l: Limits) -> Result<ClipData, ReadError> {
        self.watch.clip.read(at, want, l)
    }
    fn write(
        &self,
        clip: &ClipData,
        id: ClipId,
        expected: Generation,
    ) -> Result<WriteOutcome, WriteError> {
        let (watch, who) = (&self.watch, self.who);
        let copy = number_of(clip).expect("numbered");
        let fate = watch.fate();
        if fate != Fate::Works {
            watch.failed.fetch_add(1, Relaxed);
        }
        if fate == Fate::Fails {
            trace(|| format!("{who} can't write copy {copy}"));
            // Sometimes nobody gets to hear of it.
            if let Some(host) = self.host.as_ref().filter(|_| watch.roll() % 2 == 0) {
                for r in host.routes() {
                    r.cut();
                }
            }
            return Err(WriteError("the story says so".into()));
        }
        watch.clip.set_behaviour(Behaviour {
            write_unheard: fate == Fate::Unheard,
            ..Behaviour::default()
        });
        let before = watch.clip.generation();
        let r = watch.clip.write(clip, id, expected);
        if watch.clip.generation() != before {
            trace(|| format!("{who} writes copy {copy}: {r:?}"));
            self.watch.log.lock().unwrap().push(Wrote {
                at: Instant::now(),
                id,
                copy,
                life: self.life,
            });
            if r.is_err() {
                watch.unheard.lock().unwrap().insert(id);
                watch.look_soon(STARTING);
            } else {
                watch.engine_sees(Some(id));
            }
        }
        r
    }
    fn set_activity(&self, a: Activity) {
        self.watch.clip.set_activity(a);
        if self.watch.clip.owes_current() {
            self.watch.look_soon(STARTING);
        }
    }
}

struct Person {
    dev: Dev,
    watch: Watch,
    paused: bool,
    skew: i64,
    life: u32,
    started: Instant,
}

async fn start(may: May, lab: &Lab, i: usize, watch: Watch, life: u32, skew: i64) -> Person {
    let (mut c, mut d) = lab.config(i, skew);
    c.clipboard = Arc::new(Watched {
        watch: watch.clone(),
        life,
        who: i,
        host: may.cuts.then(|| d.host.clone()),
    });
    if watch.fails.load(Relaxed) {
        c.inline_clipboard = Some(ms(watch.roll() % 300));
    }
    d.clip = watch.clip.clone();
    let dev = d.with(Engine::start(c).await.unwrap());
    let paused = dev.view().paused;
    Person {
        dev,
        watch,
        paused,
        skew,
        life,
        started: Instant::now(),
    }
}

impl Person {
    /// The engine has not heard what is on the clipboard.
    fn is_starting(&self) -> bool {
        self.watch.clip.owes_current()
    }

    /// It is about to be paused. What it was not told of stays here too.
    fn stops_looking(&self, who: usize, copies: &mut [Copied]) {
        if !self.watch.looked.load(Relaxed) {
            return;
        }
        let mut known = copies.len();
        if self.watch.clip.has_news()
            && let Some(k) = copies.iter().rposition(|c| c.by == who)
            && self.watch.there() == Some(k)
        {
            copies[k].stays = true;
            known = k;
        }
        self.watch.known.store(known, Relaxed);
    }
}

/// The engine stops. If the user has fetched an old clip that it has not seen, the
/// next one finds that at its first look. Whatever was there before is gone.
fn doubt(who: usize, watch: &Watch, copies: &mut [Copied]) {
    let Some(k) = watch.there().filter(|k| copies[*k].by == who) else {
        return;
    };
    if copies[k].fetched && watch.clip.has_news() {
        copies[k].in_doubt = true;
        for c in copies.iter_mut().filter(|c| c.by == who) {
            c.held_from = None;
        }
    }
}

/// Somebody copies something. `unwatched` means that their engine doesn't see
/// it happen.
fn copy(
    may: May,
    who: usize,
    watch: &Watch,
    unwatched: bool,
    copies: &mut Vec<Copied>,
    next: &mut impl FnMut() -> u64,
) {
    // It can't be said which came first, a copy or a write that nobody saw.
    if !watch.unheard.lock().unwrap().is_empty() && !watch.clip.owes_current() {
        watch.clip.report();
    }
    let k = copies.len();
    let unknown = may.unknown && next().is_multiple_of(10);
    let secret = !unknown && may.private && next().is_multiple_of(8);
    let old = (may.history && !unknown && !secret && next().is_multiple_of(5))
        .then(|| watch.fetchable(next()))
        .flatten();
    let stays = secret || unwatched || unknown;
    let at = Instant::now();
    copies.push(Copied {
        at,
        by: who,
        stays,
        held_from: stays.then_some(at),
        fetched: old.is_some(),
        in_doubt: false,
    });
    let note = if stays { ", which stays" } else { "" };
    let how = if old.is_some() { "fetches" } else { "copies" };
    trace(|| {
        format!(
            "{who} {how} {k}{note}{}",
            if unknown { ", unknown" } else { "" }
        )
    });
    *watch.copied.lock().unwrap() = at;
    if unknown {
        // Before anybody hears of it.
        let next = Generation(watch.clip.generation().0 + 1);
        *watch.unknown.lock().unwrap() = Some((next, k));
        watch.clip.user_copy_unknown();
        return;
    }
    let data = if may.large && next().is_multiple_of(4) {
        image(k, (300 << 10) + (next() % (3 << 20)) as usize)
    } else {
        ClipData::text(format!("{k} copied by {who}"))
    };
    if let Some(id) = old {
        // It has a number of its own, so that it can be told from the first time.
        watch.clip.user_fetches(id, data);
        return;
    }
    let flags = Flags {
        concealed: secret,
        ..Flags::default()
    };
    watch.clip.user_copy_with(data, flags);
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

/// Prints what happens when `CLIPSYNC_SIM_TRACE` is set. Use it with one seed.
fn trace(what: impl FnOnce() -> String) {
    thread_local!(static START: Instant = Instant::now());
    if std::env::var_os("CLIPSYNC_SIM_TRACE").is_some() {
        println!("{:>10.3?} {}", START.with(|s| s.elapsed()), what());
    }
}

/// Runs one story and returns everything that went wrong in it.
async fn story(seed: u64, may: May) -> Vec<String> {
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

type Route = (
    usize,
    usize,
    Arc<clipsync_core::testing::Shaper>,
    Option<Instant>,
);

/// What the screens may not claim, whatever else is going on.
fn honest(people: &[Person], routes: &[Route], wrong: &mut Vec<String>) {
    for (i, p) in people.iter().enumerate() {
        let v = p.dev.view();
        for (j, q) in people.iter().enumerate().filter(|(j, _)| *j != i) {
            let mut between = routes.iter().filter(|r| (r.0, r.1) == (i.min(j), i.max(j)));
            // An idle dead device may take 5 s to notice.
            let long_gone = between.all(|r| r.3.is_some_and(|t| t.elapsed() > secs(6)))
                && p.started.elapsed() > secs(6);
            let state = find(&v, q.dev.id).map(|d| d.state);
            if long_gone && state == Some(DeviceState::Connected) {
                wrong.push(format!(
                    "honest: {i} says {j} is connected, and it can't be"
                ));
            }
            let Some(last) = &v.last else { continue };
            let said = last
                .deliveries
                .iter()
                .find(|(d, _)| *d == q.dev.id)
                .map(|(_, s)| *s);
            if said == Some(Delivery::OnClipboard)
                && !q.watch.log.lock().unwrap().iter().any(|w| w.id == last.id)
                && last.from != Some(q.dev.id)
            {
                wrong.push(format!(
                    "honest: {i} says {j} has a clip on its clipboard. It never did"
                ));
            }
        }
    }
}

fn judge(
    may: May,
    people: &[Person],
    copies: &[Copied],
    restarts: &[(usize, Instant)],
    wrong: &mut Vec<String>,
) {
    let logs: Vec<_> = people.iter().map(|p| p.watch.log.lock().unwrap()).collect();
    let forgot = |who: usize, since: Instant| restarts.iter().any(|(i, t)| *i == who && *t > since);

    for (i, log) in logs.iter().enumerate() {
        let mut once = HashSet::new();
        for w in log.iter() {
            if !once.insert((w.id, w.life)) {
                wrong.push(format!("once: copy {} was written to {i} twice", w.copy));
            }
            // Nothing older may replace what this person copied here.
            let own = copies.iter().rfind(|c| c.by == i && c.at <= w.at);
            if let Some(own) = own
                && !own.in_doubt
                && own.at > copies[w.copy].at + may.close()
            {
                let why = if restarts
                    .iter()
                    .any(|(r, t)| *r == i && *t > own.at && *t <= w.at)
                {
                    "own-after-restart"
                } else {
                    "own"
                };
                wrong.push(format!(
                    "{why}: copy {} replaced {i}'s own, made {:?} later",
                    w.copy,
                    own.at - copies[w.copy].at
                ));
            }
        }
    }

    // The newest copy that anybody could still pass on. Whoever received it
    // can, until they restart or copy something private. After a restart the
    // engine knows its own clip by the marker and leaves it alone, but it does
    // not read it again, so it has nothing to give.
    let written_elsewhere = |k: usize| {
        logs.iter()
            .enumerate()
            .filter(|(i, _)| *i != copies[k].by)
            .any(|(i, l)| {
                let covered = |t| copies.iter().any(|o| o.by == i && o.held_from >= Some(t));
                l.iter()
                    .any(|w| w.copy == k && !forgot(i, w.at) && !covered(w.at))
            })
    };
    let only_shows = |i: usize, k: usize| {
        let c = &copies[k];
        let since = if c.by == i {
            c.fetched.then_some(c.at)
        } else {
            logs[i].iter().rfind(|w| w.copy == k).map(|w| w.at)
        };
        since.is_some_and(|t| forgot(i, t))
    };
    let reachable = |k: &usize| {
        let c = &copies[*k];
        // In the order they were made, as both can fall in one millisecond.
        let hidden = copies[*k..].iter().any(|o| o.by == c.by && o.stays);
        !c.stays && (written_elsewhere(*k) || !(hidden || forgot(c.by, c.at)))
    };
    let newest = (0..copies.len()).rev().find(reachable);
    let mut has = BTreeMap::new();
    for (i, p) in people.iter().enumerate() {
        let held = |k: usize| copies[k].held_from.filter(|_| copies[k].by == i);
        let since = |k: usize| held(k).unwrap_or(copies[k].at);
        let own = (0..copies.len())
            .filter(|k| held(*k).is_some())
            .max_by_key(|k| since(*k));
        let want = newest.into_iter().chain(own).max_by_key(|k| since(*k));
        let got = p.watch.there();
        has.insert(i, got);
        let (Some(w), Some(g)) = (want, got) else {
            if want.is_some() {
                wrong.push(format!("same: {i} has nothing, not copy {want:?}"));
            }
            continue;
        };
        let near = since(w).saturating_duration_since(since(g)) < may.close();
        if w != g && !near {
            wrong.push(format!(
                "same: {i} has copy {g} by {} and not {w} by {}, made {:?} later",
                copies[g].by,
                copies[w].by,
                since(w).saturating_duration_since(since(g))
            ));
        }
        // Everybody has answered by now, one way or the other.
        let v = p.dev.view();
        for (to, d) in v.last.iter().flat_map(|l| &l.deliveries) {
            if matches!(
                d,
                Delivery::Waiting
                    | Delivery::Sending { .. }
                    | Delivery::Retrying
                    | Delivery::Received
            ) {
                let to = people.iter().position(|q| q.dev.id == *to);
                wrong.push(format!("stuck: {i} still shows {d:?} for {to:?}"));
            }
        }
    }
    // Copies made almost together may go either way, but the same way for all.
    let sharing: HashSet<_> = has
        .iter()
        .filter(|(i, k)| {
            let private = |k: usize| copies[k].by == **i && copies[k].held_from.is_some();
            !k.is_some_and(|k| private(k) || only_shows(**i, k))
        })
        .map(|(_, k)| *k)
        .collect();
    if sharing.len() > 1 {
        let times = || sharing.iter().flatten().map(|k| copies[*k].at);
        let apart = times().max().zip(times().min()).map(|(a, b)| a - b);
        let kind = if apart.is_some_and(|d| d < may.close()) {
            "tie"
        } else {
            "same"
        };
        wrong.push(format!("{kind}: they ended up apart: {has:?}"));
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

// Single cases that the stories or the review turned up. Each failed on the
// engine of 25 December 2026.

const SECRET: Flags = Flags {
    concealed: true,
    transient: false,
    auto_generated: false,
    apple_remote: false,
};

#[test]
fn breaker_resets_without_known_input() {
    let mut s = clipsync_core::clip::SyncState::new(DeviceId([1; 32]));
    s.found(Generation(0), None, true, 0, 0);
    let mut o = clipsync_core::clip::SyncState::new(DeviceId([2; 32]));
    for i in 0..4u64 {
        let now = 1000 + i * 100;
        let c = o
            .local_copy(ClipData::text(format!("in {i}")), now, now, now, None)
            .unwrap();
        s.accept(c.meta.clone(), c.data.clone(), now, 0);
        s.written(c.meta.id, Generation(i), now);
        s.local_copy(
            ClipData::text(format!("out {i}")),
            now + 5,
            now + 5,
            now + 5,
            None,
        );
    }
    assert!(s.breaker_tripped());
    // A day later the user copies something, on a system that can't tell when.
    let day = 86_400_000;
    assert!(
        s.local_copy(ClipData::text("a day later"), day, day, day, None)
            .is_some(),
        "still tripped a day later"
    );
}

#[tokio::test(start_paused = true)]
async fn copying_again_after_the_other_made_a_private_copy() {
    let (_l, a, b) = pair_up().await;
    a.copy("user@example.com");
    b.until_text("user@example.com", ms(50)).await;
    sleep(secs(5)).await;
    b.clip.user_copy_with(ClipData::text("hunter2"), SECRET);
    sleep(secs(5)).await;
    a.copy("user@example.com");
    b.until_text("user@example.com", secs(5)).await;
}

#[tokio::test(start_paused = true)]
async fn copying_again_after_a_failed_write() {
    let (_l, a, b) = pair_up().await;
    b.clip.set_behaviour(clipsync_clipboard::fake::Behaviour {
        write_fails: true,
        ..Default::default()
    });
    a.copy("x");
    sleep(secs(2)).await;
    println!(
        "a shows {:?}; b's last clip has size {:?}",
        a.delivery(&b),
        b.view().last.as_ref().map(|l| l.size)
    );
    b.clip.set_behaviour(Default::default());
    a.copy("x");
    b.until_text("x", secs(5)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_read_of_an_older_copy_loses_to_a_newer_one() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start_with(0, 0, |c| c.inline_clipboard = None).await;
    let b = lab.start_with(1, 0, |c| c.inline_clipboard = None).await;
    meet(&[&a, &b]).await;
    b.clip.set_behaviour(clipsync_clipboard::fake::Behaviour {
        read_delay: ms(1500),
        ..Default::default()
    });
    b.copy("older, on b");
    sleep(ms(700)).await;
    a.copy("newer, on a");
    sleep(ms(2500)).await;
    println!("a has {:?}, b has {:?}", a.text(), b.text());
    assert_eq!(a.text(), "newer, on a");
}

async fn restart(lab: &Lab, i: usize, old: Dev) -> Dev {
    old.host.power_off();
    old.send(Command::Shutdown);
    sleep(ms(500)).await;
    let (mut c, mut d) = lab.config(i, 0);
    c.clipboard = Arc::new(old.clip.clone());
    d.clip = old.clip.clone();
    d.with(Engine::start(c).await.unwrap())
}

#[tokio::test(start_paused = true)]
async fn a_restart_keeps_the_users_own_copy() {
    let (lab, a, b) = pair_up().await;
    a.copy("older");
    b.until_text("older", ms(50)).await;
    sleep(secs(60)).await;
    b.clip.user_copy_with(ClipData::text("hunter2"), SECRET);
    sleep(secs(60)).await;
    let b = restart(&lab, 1, b).await;
    a.until_state(&b, DeviceState::Connected, secs(12)).await;
    sleep(secs(5)).await;
    assert_eq!(b.text(), "hunter2");
}

#[tokio::test(start_paused = true)]
async fn three_that_return_at_once_agree() {
    let mut apart = 0;
    for _ in 0..20 {
        let lab = Lab::new(&["alpha", "beta", "gamma"], false);
        let d = lab.all().await;
        for r in d.iter().flat_map(|d| d.host.routes()) {
            r.set_delay(ms(3));
            r.set_mode(Mode::Down);
        }
        sleep(secs(2)).await;
        d[0].copy("first");
        sleep(secs(5)).await;
        d[1].copy("second");
        sleep(secs(20)).await;
        for r in d.iter().flat_map(|d| d.host.routes()) {
            r.set_mode(Mode::Open);
        }
        for x in &d {
            x.send(Command::NetworkChanged);
        }
        meet(&d.iter().collect::<Vec<_>>()).await;
        sleep(secs(60)).await;
        let t: Vec<_> = d.iter().map(Dev::text).collect();
        if t.iter().any(|t| t != "second") {
            apart += 1;
            println!("{t:?}");
        }
    }
    assert_eq!(apart, 0, "of 20");
}

#[tokio::test(start_paused = true)]
async fn pausing_stops_a_transfer() {
    let (_l, a, b) = pair_up().await;
    a.host.routes()[0].set_rate(Some(50_000_000));
    a.clip.user_copy(ClipData::png(png(10 << 20, 1)));
    sleep(ms(200)).await;
    a.send(Command::SetPaused { paused: true });
    sleep(secs(10)).await;
    assert_eq!(b.arrivals(), 0, "it arrived although sharing was paused");
}

#[tokio::test(start_paused = true)]
async fn a_clip_kept_for_a_paused_device_keeps_its_age() {
    let lab = Lab::new(&["alpha", "beta", "gamma"], false);
    let d = lab.all().await;
    let (a, b, c) = (&d[0], &d[1], &d[2]);
    b.send(Command::SetPaused { paused: true });
    sleep(secs(1)).await;
    a.copy("older");
    c.until_text("older", ms(50)).await;
    sleep(secs(60)).await;
    c.host.set_mode(Mode::Down);
    sleep(secs(60)).await;
    c.copy("newer");
    sleep(secs(60)).await;
    b.send(Command::SetPaused { paused: false });
    b.until_text("older", secs(1)).await;
    // Only B can reach C.
    lab.net.route("10.0.0.2", "10.0.0.3").set_mode(Mode::Open);
    b.until_state(c, DeviceState::Connected, secs(12)).await;
    sleep(secs(5)).await;
    assert_eq!((b.text(), c.text()), ("newer".into(), "newer".into()));
}

#[tokio::test(start_paused = true)]
async fn an_old_clip_is_offered_after_a_long_pause() {
    let (_l, a, b) = pair_up().await;
    b.send(Command::SetPaused { paused: true });
    sleep(secs(1)).await;
    a.copy("missed");
    sleep(secs(400)).await;
    b.send(Command::SetPaused { paused: false });
    sleep(secs(30)).await;
    assert!(
        b.sees(&a).has_older_clip || b.text() == "missed",
        "nothing says that a clip was missed"
    );
}

#[tokio::test(start_paused = true)]
async fn a_transfer_that_was_overtaken_is_answered() {
    let lab = Lab::new(&["alpha", "beta", "gamma"], false);
    let d = lab.all().await;
    let (a, b, c) = (&d[0], &d[1], &d[2]);
    lab.net.route("10.0.0.1", "10.0.0.3").set_mode(Mode::Down);
    lab.net
        .route("10.0.0.1", "10.0.0.2")
        .set_rate(Some(50_000_000));
    sleep(secs(5)).await;
    a.clip.user_copy(ClipData::png(png(10 << 20, 1)));
    sleep(ms(300)).await;
    c.copy("from gamma");
    b.until_text("from gamma", ms(100)).await;
    sleep(secs(1)).await;
    assert!(
        matches!(a.delivery(b), Some(Delivery::Refused { .. })),
        "{:?}",
        a.delivery(b)
    );
    // Alpha can't hear from gamma, so beta passes on what overtook its image.
    a.until_text("from gamma", secs(10)).await;
}

#[tokio::test(start_paused = true)]
async fn a_restless_network_does_not_get_a_friend_banned() {
    let lab = Lab::new(&["alpha", "beta"], false);
    // A doesn't know where B is, so only B can dial.
    let nowhere = addrs(&["10.0.0.99".into()], PORT);
    let (pa, pb) = (lab.path(0), lab.path(1));
    introduce(&[
        (&pa, "alpha", addrs(&lab.ips[0], PORT)),
        (&pb, "beta", nowhere.clone()),
    ])
    .unwrap();
    let a = lab.start(0).await;
    let b = lab.start_with(1, 0, |c| c.advertise = Some(nowhere)).await;
    meet(&[&a, &b]).await;
    let r = lab.net.route("10.0.0.1", "10.0.0.2");
    r.set_delay(ms(60));
    for _ in 0..45 {
        b.send(Command::NetworkChanged);
        sleep(ms(200)).await;
    }
    r.cut();
    b.until_lost(&a, secs(1)).await;
    let took = b.until_state(&a, DeviceState::Connected, secs(90)).await;
    println!("b was back after {took:?}");
    assert!(took < secs(12));
}

#[tokio::test(start_paused = true)]
async fn copying_the_same_again_while_apart() {
    let (_l, a, b) = pair_up().await;
    a.copy("x");
    b.until_text("x", ms(50)).await;
    a.host.set_mode(Mode::Down);
    sleep(secs(2)).await;
    b.copy("y");
    sleep(secs(2)).await;
    a.copy("x");
    sleep(secs(2)).await;
    a.host.set_mode(Mode::Open);
    a.until_state(&b, DeviceState::Connected, secs(12)).await;
    sleep(secs(30)).await;
    println!(
        "a has {:?}, b has {:?}, a says {:?}",
        a.text(),
        b.text(),
        a.delivery(&b)
    );
    assert_eq!(a.text(), b.text());
}

/// Copies into a dead connection, then does `then`, and is apart for `minutes`.
async fn unanswered(minutes: u64, then: impl Fn(&Dev)) -> (Lab, Dev, Dev) {
    let (lab, a, b) = pair_up().await;
    b.copy("before");
    a.until_text("before", ms(50)).await;
    a.host.set_mode(Mode::Dropping);
    a.copy("into the void");
    sleep(secs(5)).await;
    then(&a);
    sleep(secs(minutes * 60)).await;
    a.host.set_mode(Mode::Open);
    a.until_state(&b, DeviceState::Connected, secs(15)).await;
    sleep(secs(45)).await;
    println!("after {minutes} minutes b has {:?}", b.text());
    (lab, a, b)
}

#[tokio::test(start_paused = true)]
async fn an_hour_old_clip_is_not_applied() {
    let (_l, _a, b) = unanswered(60, |a| {
        a.clip.user_copy_with(ClipData::text("hunter2"), SECRET);
    })
    .await;
    assert_eq!(b.text(), "before");
}

#[tokio::test(start_paused = true)]
async fn nothing_is_sent_while_paused() {
    let (_l, _a, b) = unanswered(1, |a| a.send(Command::SetPaused { paused: true })).await;
    assert_eq!(b.text(), "before");
}

/// One path, right clocks, one person. The network stalls for a moment.
#[tokio::test(start_paused = true)]
async fn a_copy_right_after_a_stall_is_not_lost() {
    let (mut lost, mut n) = (0, 0);
    for stall in (1600..3600).step_by(300) {
        for idle in [0, 1000, 2000] {
            let (_l, a, b) = pair_up().await;
            let r = a.host.routes().remove(0);
            r.set_delay(ms(10));
            sleep(secs(5) + ms(idle)).await;
            r.set_mode(Mode::Frozen);
            a.copy("one");
            sleep(ms(stall)).await;
            r.set_mode(Mode::Open);
            a.copy("two");
            sleep(secs(60)).await;
            n += 1;
            if b.text() != "two" {
                lost += 1;
                if lost == 1 {
                    println!(
                        "stalled {stall} ms, idle {idle}: a minute later b has {:?}, both connected: {}, a says {:?}",
                        b.text(),
                        a.sees(&b).state == DeviceState::Connected
                            && b.sees(&a).state == DeviceState::Connected,
                        a.delivery(&b)
                    );
                }
            }
        }
    }
    assert_eq!(lost, 0, "of {n}");
}

/// A clip is being checked on another thread as its sender is removed.
#[tokio::test(start_paused = true)]
async fn nothing_arrives_from_a_removed_device() {
    let mut late = 0;
    for i in 0..60u64 {
        let (_l, a, b) = pair_up().await;
        a.clip.user_copy(ClipData::png(png(8 << 20, i)));
        // Up to the moment that everything has arrived but not been checked.
        while !matches!(a.delivery(&b), Some(Delivery::Sending { sent, .. }) if sent >= 7 << 20)
            && b.arrivals() == 0
        {
            tokio::task::yield_now().await;
        }
        if b.arrivals() > 0 {
            continue;
        }
        b.send(Command::RemoveDevice {
            device: a.id,
            and_introduced: false,
        });
        let mut v = b.engine.view();
        v.wait_for(|v| v.devices.is_empty()).await.unwrap();
        let before = b.arrivals();
        sleep(secs(1)).await;
        late += b.arrivals() - before;
    }
    assert_eq!(late, 0, "of 60 arrived after the removal");
}

/// Pausing halfway leaves half a clip on the other side, which must not be
/// taken for one that is still on its way.
#[tokio::test(start_paused = true)]
async fn a_transfer_begins_again_after_a_short_pause() {
    let (_l, a, b) = pair_up().await;
    a.host.routes()[0].set_rate(Some(50_000_000));
    a.clip.user_copy(ClipData::png(png(4 << 20, 1)));
    for _ in 0..3 {
        sleep(ms(200)).await;
        a.send(Command::SetPaused { paused: true });
        sleep(ms(50)).await;
        a.send(Command::SetPaused { paused: false });
    }
    a.until_delivery(&b, Delivery::OnClipboard, secs(3)).await;
    assert_eq!(b.arrivals(), 1);
}
