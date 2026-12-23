//! A fake clipboard that takes its time, fails now and then, and keeps a log.

use super::{May, trace};
use crate::*;
use clipsync_clipboard::fake::Behaviour;
use clipsync_clipboard::{
    Access, Activity, ClipId, Event as Seen, EventSink, Format, Generation, Limits, ReadError,
    Snapshot, WriteError, WriteOutcome,
};
use std::{
    collections::HashSet,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
};

/// How long the clipboard takes to say what is on it, at most, in milliseconds.
/// Mostly as long as a program takes to start.
const STARTING: &[u64] = &[50, 400, 400, 3000];

/// The engine heard what is on the clipboard, at a start or after a pause.
pub(super) struct Look {
    pub(super) at: Instant,
    pub(super) copy: Option<usize>,
    /// How many copies there were when it last looked, all of which it knew.
    pub(super) known: usize,
    /// When it last wrote something.
    pub(super) wrote: Option<Instant>,
    pub(super) life: u32,
}

/// What outlives the engine.
#[derive(Clone)]
pub(super) struct Watch {
    pub(super) clip: FakeClipboard,
    pub(super) log: Arc<Mutex<Vec<Wrote>>>,
    pub(super) looks: Arc<Mutex<Vec<Look>>>,
    /// See `Look::known`.
    pub(super) known: Arc<AtomicUsize>,
    /// The engine has heard what is there since it started.
    pub(super) looked: Arc<AtomicBool>,
    /// When its person last copied something.
    pub(super) copied: Arc<Mutex<Instant>>,
    dice: Arc<Mutex<u64>>,
    /// Counts the waits, so that none ends another.
    pub(super) waits: Arc<AtomicU64>,
    /// Which copy it is, if something is there that has no number.
    pub(super) unknown: Arc<Mutex<Option<(Generation, usize)>>>,
    /// The marker that the engine last heard of.
    marker: Arc<Mutex<Option<ClipId>>>,
    /// Writes that seemed to fail, and that the engine has not seen since.
    pub(super) unheard: Arc<Mutex<HashSet<ClipId>>>,
    /// Writes may go wrong at the moment.
    pub(super) fails: Arc<AtomicBool>,
    /// How many did.
    pub(super) failed: Arc<AtomicUsize>,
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
    pub(super) fn new(seed: u64, may: May) -> Self {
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

    pub(super) fn roll(&self) -> u64 {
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
    pub(super) fn there(&self) -> Option<usize> {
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
    pub(super) fn fetchable(&self, pick: u64) -> Option<ClipId> {
        if !self.looked.load(Relaxed) {
            return None;
        }
        let (now, unheard) = (*self.marker.lock().unwrap(), self.unheard.lock().unwrap());
        let mut ids: Vec<_> = self.log.lock().unwrap().iter().map(|w| w.id).collect();
        ids.retain(|id| Some(*id) != now && !unheard.contains(id));
        (!ids.is_empty()).then(|| ids[(pick % ids.len() as u64) as usize])
    }

    /// It will look, but not yet.
    pub(super) fn look_soon(&self, within: &[u64]) {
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

pub(super) struct Wrote {
    pub(super) at: Instant,
    pub(super) id: ClipId,
    pub(super) copy: usize,
    /// How many times the device had started.
    pub(super) life: u32,
}

/// The fake clipboard, with a note of when the engine wrote what.
pub(super) struct Watched {
    pub(super) watch: Watch,
    /// If its lines may break.
    pub(super) host: Option<Arc<MemHost>>,
    pub(super) life: u32,
    pub(super) who: usize,
}

/// Which copy this content is. Every copy carries its number.
fn number_of(d: &ClipData) -> Option<usize> {
    if let Some(t) = d.as_text() {
        return t.split_whitespace().next()?.parse().ok();
    }
    let p = d.get(Format::Png)?;
    Some(u64::from_be_bytes(p[24..32].try_into().ok()?) as usize)
}

pub(super) fn image(n: usize, len: usize) -> ClipData {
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
