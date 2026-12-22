//! The rules for which clip wins, with no networking and no clock of its own.
//!
//! What a device holds is one register, and the later stamp wins. That is the
//! whole rule, for a clip just copied, one that waited while two devices were
//! apart, and one passed on by a third. So it never matters in what order clips
//! arrive, how often, or by which route.
//!
//! A stamp is the time of copying by a clock that all the devices share. Each
//! follows the fastest one it has heard of, and it runs on between messages.
//! When a device learns that its own was slow, it moves the stamp of its clip
//! along with the clock.

use crate::{identity::DeviceId, wire};
use bytes::{Bytes, BytesMut};
use clipsync_clipboard::{ClipData, ClipId, Format, Generation};
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, sync::Arc};

/// After being apart, a clip older than this never replaces a clipboard.
pub const STALE_MS: u64 = 5 * 60 * 1000;
const YEAR_MS: u64 = 365 * 24 * 3600 * 1000;
/// How far another device can move our clock at once. Clocks that are merely
/// wrong differ by less, even one that has lost its battery.
const LEAP_MS: u64 = 100 * YEAR_MS;
/// It can do that again after this long. So a device that makes up the time
/// needs most of a year to reach the end of the numbers, where nothing could
/// beat its clip. And devices that it took to different places soon meet again.
/// If each refused what is too late by its own clock, they would not.
const LEAP_EVERY_MS: u64 = 5000;
/// Far more copies than anybody makes in one millisecond.
const MAX_COUNTER: u32 = 1 << 20;
/// Clocks differ by about as long as messages take. Only more than this shows
/// that ours was wrong.
const CLOSE_MS: u64 = 100;
/// A message can be stuck for this long before its connection is given up. So
/// this much may be missing from the age of a clip that came by one, and from
/// what we believe about the clock.
const STUCK_MS: u64 = 5000;
/// How long to have others wait until we know what is on our clipboard. After
/// that something is wrong with it, and they should hear so.
const LOOKING_MS: u64 = 10_000;
/// A program that writes our clip back does it within this time.
const ECHO_MS: u64 = 1000;
/// How long a program that rewrites clips must leave them alone before we trust
/// it again, on a system that can't tell when the user last did something.
const CALM_MS: u64 = 60_000;

/// When something was copied, by the clock that all the devices share. Always
/// larger than any stamp its device had seen.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct Stamp {
    pub ms: u64,
    pub counter: u32,
}

impl Stamp {
    fn from_wire(ms: u64, counter: u32) -> Option<Self> {
        (counter <= MAX_COUNTER).then_some(Self { ms, counter })
    }
    fn next(self) -> Self {
        if self.counter < MAX_COUNTER {
            Self {
                counter: self.counter + 1,
                ..self
            }
        } else {
            Self {
                ms: self.ms.saturating_add(1),
                counter: 0,
            }
        }
    }
}

/// What decides between two clips. The ID matters only if the stamps are equal.
pub type Rank = (Stamp, ClipId);

#[derive(Clone, PartialEq, Debug)]
pub struct ClipMeta {
    pub id: ClipId,
    /// The device it was copied on.
    pub origin: DeviceId,
    pub stamp: Stamp,
    pub hash: [u8; 32],
    pub parts: Vec<(Format, u64)>,
}

impl ClipMeta {
    pub fn rank(&self) -> Rank {
        (self.stamp, self.id)
    }
    pub fn size(&self) -> u64 {
        self.parts.iter().map(|(_, n)| n).sum()
    }
    pub fn is_small(&self) -> bool {
        self.size() <= wire::INLINE_MAX
    }

    /// Checks everything a peer could get wrong before any content is kept.
    /// Only the stamp still has to pass `SyncState::believed`.
    pub fn from_wire(c: &wire::Clip) -> Option<Self> {
        let stamp = Stamp::from_wire(c.stamp_ms, c.stamp_counter)?;
        if c.parts.is_empty() || c.parts.len() > 8 {
            return None;
        }
        let mut parts: Vec<(Format, u64)> = Vec::new();
        for p in &c.parts {
            let f = match p.format {
                1 => Format::Text,
                2 => Format::Html,
                3 => Format::Rtf,
                4 => Format::Png,
                _ => return None,
            };
            if p.size == 0 || p.size > wire::CLIP_MAX || parts.iter().any(|(k, _)| *k == f) {
                return None;
            }
            parts.push((f, p.size));
        }
        Some(Self {
            id: ClipId(c.id.as_slice().try_into().ok()?),
            origin: DeviceId::from_slice(&c.origin)?,
            stamp,
            hash: c.hash.as_slice().try_into().ok()?,
            parts,
        })
    }

    pub fn to_wire(&self, age_ms: u64, inline: Option<Bytes>) -> wire::Clip {
        wire::Clip {
            id: self.id.0.to_vec(),
            origin: self.origin.0.to_vec(),
            stamp_ms: self.stamp.ms,
            stamp_counter: self.stamp.counter,
            age_ms,
            hash: self.hash.to_vec(),
            parts: self
                .parts
                .iter()
                .map(|(f, size)| wire::Part {
                    format: match f {
                        Format::Text => 1,
                        Format::Html => 2,
                        Format::Rtf => 3,
                        Format::Png => 4,
                        // `changed` leaves neither in a clip.
                        Format::Files | Format::Url => 0,
                    },
                    size: *size,
                })
                .collect(),
            inline,
        }
    }

    /// Splits the joined bytes back into formats and checks them.
    pub fn assemble(&self, all: Bytes) -> Option<ClipData> {
        if all.len() as u64 != self.size() {
            return None;
        }
        let mut at = 0;
        let mut data = ClipData::default();
        for (f, n) in &self.parts {
            let b = all.slice(at..at + *n as usize);
            at += *n as usize;
            match f {
                Format::Text | Format::Html if std::str::from_utf8(&b).is_err() => return None,
                Format::Png if !clipsync_clipboard::png_is_reasonable(&b) => return None,
                _ => {}
            }
            data.parts.push((*f, b));
        }
        (content_hash(&data) == self.hash).then_some(data)
    }
}

pub fn content_hash(d: &ClipData) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    for (f, b) in &d.parts {
        h.update(&[*f as u8]);
        h.update(&(b.len() as u64).to_le_bytes());
        h.update(b);
    }
    *h.finalize().as_bytes()
}

pub fn join(d: &ClipData) -> Bytes {
    if let [(_, only)] = d.parts.as_slice() {
        return only.clone();
    }
    let mut b = BytesMut::with_capacity(d.len());
    for (_, p) in &d.parts {
        b.extend_from_slice(p);
    }
    b.freeze()
}

/// A clip with its content.
#[derive(Clone)]
pub struct OutClip {
    pub meta: ClipMeta,
    pub data: ClipData,
}

/// Where the current clip is, as opposed to where it should be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    OnClipboard,
    /// On its way there. What it is to replace is still on the clipboard.
    Writing,
}

#[derive(Clone)]
pub struct Current {
    pub id: ClipId,
    pub stamp: Stamp,
    /// How far ahead the shared clock was when it got that stamp.
    ahead: u64,
    /// By the boot clock. None if it was there before we started.
    pub copied_at: Option<u64>,
    /// Copied on this device, so we know exactly when.
    pub made_here: bool,
    /// The marker that the clipboard shows, if we wrote it. Not always `id`, as
    /// a clip gets a new one when somebody copies the same content again.
    pub marker: Option<ClipId>,
    /// When it became the current one here, by the same clock.
    pub here_since: u64,
    /// None when it stays on this device, or we never saw its content.
    pub clip: Option<Arc<OutClip>>,
    pub place: Place,
}

impl Current {
    pub fn rank(&self) -> Rank {
        (self.stamp, self.id)
    }
    pub fn age_ms(&self, now: u64) -> u64 {
        self.copied_at.map_or(u64::MAX, |t| now.saturating_sub(t))
    }
    fn stamp_anew(&mut self, stamp: Stamp, ahead: u64) {
        (self.stamp, self.ahead) = (stamp, ahead);
        if let Some(c) = &mut self.clip {
            Arc::make_mut(c).meta.stamp = stamp;
        }
    }
}

/// What to do with a clip that another device offers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    /// Later than ours.
    Take,
    /// It is on the clipboard already.
    Have,
    /// It is about to be.
    Coming,
    No(wire::Refusal),
}

/// What a device says it holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Told {
    pub id: ClipId,
    pub stamp: Stamp,
    pub age_ms: u64,
    /// It can't be had from there. A password, for example.
    pub private: bool,
}

impl Told {
    /// None if it holds nothing, or says something absurd. Its stamp still has
    /// to pass `SyncState::believed`.
    pub fn from_wire(c: &wire::ClipState) -> Option<Self> {
        Some(Self {
            id: ClipId(c.id.as_slice().try_into().ok()?),
            stamp: Stamp::from_wire(c.stamp_ms, c.stamp_counter)?,
            age_ms: c.age_ms,
            private: c.private,
        })
    }
    pub fn to_wire(told: Option<Self>, paused: bool, looking: bool) -> wire::ClipState {
        let nothing = wire::ClipState {
            paused,
            looking,
            ..Default::default()
        };
        told.map_or(nothing, |t| wire::ClipState {
            id: t.id.0.to_vec(),
            stamp_ms: t.stamp.ms,
            stamp_counter: t.stamp.counter,
            age_ms: t.age_ms,
            private: t.private,
            paused,
            looking,
        })
    }
    pub fn rank(&self) -> Rank {
        (self.stamp, self.id)
    }
}

/// What to remember of a clip we wrote, for when we find it after a restart.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Known {
    marker: ClipId,
    stamp: Stamp,
    /// By the ordinary clock.
    copied_ms: u64,
}

/// A copy the user made whose content we don't have yet.
struct Reading {
    id: ClipId,
    /// What to go back to if it turns out that nobody copied anything.
    before: Option<Current>,
}

/// Every `now` is by the boot clock, and every `wall` by the ordinary one.
pub struct SyncState {
    me: DeviceId,
    /// How far the shared clock is ahead of the boot clock.
    ahead: u64,
    /// The same a while ago, and when that was. Leaps count from there.
    settled: (u64, u64),
    /// The largest stamp seen here.
    last: Stamp,
    pub current: Option<Current>,
    /// What is on the clipboard while the current one is not. If writing that
    /// fails, this is still what we hold.
    replaced: Option<Current>,
    reading: Option<Reading>,
    generation: Option<Generation>,
    /// The last one in which there was nothing. The app that cleared the
    /// clipboard may write to it later, and that makes no new one.
    emptied: Option<Generation>,
    /// Since when we have been waiting to hear what is on the clipboard, or None
    /// if we know. Until then the user may have copied something that we would
    /// write over, or have cleared what we would still give away. So nothing
    /// is taken in and nothing given.
    looking_since: Option<u64>,
    /// What is being written, and the generation we knew of when that began.
    writing: Option<(Current, Generation)>,
    /// What our latest writes made, as the clipboard may be slow to report them.
    written: VecDeque<Generation>,
    /// Clips whose writing failed since the clipboard last changed, or took so
    /// long that we gave up. In that case they may turn up after all. Only the
    /// latest has its content.
    given_up: VecDeque<Current>,
    last_write: Option<u64>,
    /// From before we started.
    known: Option<Known>,
    rewrites: VecDeque<u64>,
    breaker_since: Option<u64>,
}

impl SyncState {
    pub fn new(me: DeviceId) -> Self {
        Self {
            me,
            ahead: 0,
            settled: (0, 0),
            last: Stamp::default(),
            current: None,
            replaced: None,
            reading: None,
            generation: None,
            emptied: None,
            looking_since: Some(0),
            writing: None,
            written: VecDeque::new(),
            given_up: VecDeque::new(),
            last_write: None,
            known: None,
            rewrites: VecDeque::new(),
            breaker_since: None,
        }
    }

    /// The clipboard was not watched, and now it is again. What we knew about it
    /// counts for nothing until `found`.
    pub fn look_again(&mut self, now: u64) {
        self.looking_since = Some(now);
    }

    /// Whether others should wait until we know what is there.
    pub fn is_looking(&self, now: u64) -> bool {
        self.looking_since
            .is_some_and(|t| now.saturating_sub(t) < LOOKING_MS)
    }

    /// The current clip, if we know that it is on the clipboard.
    pub fn shown(&self) -> Option<&Current> {
        let known = self.looking_since.is_none();
        let current = self.current.as_ref().filter(|_| known);
        current.filter(|c| c.place == Place::OnClipboard)
    }

    /// What is on the clipboard as far as we know, even while another is on its
    /// way there.
    fn still_there(&self) -> Option<&Current> {
        let there = |c: &&Current| c.place == Place::OnClipboard;
        self.current
            .as_ref()
            .filter(there)
            .or(self.replaced.as_ref())
    }

    // The shared clock

    /// The time to tell other devices, so that their next copy beats every
    /// stamp seen here. Only milliseconds travel, so a counter rounds up.
    pub fn clock_ms(&self, now: u64) -> u64 {
        let past_last = self
            .last
            .ms
            .saturating_add(u64::from(self.last.counter > 0));
        now.saturating_add(self.ahead).max(past_last)
    }

    /// Another device told us the time, or our own clock did. True if ours was
    /// so slow that the current clip got a new stamp.
    pub fn observe(&mut self, ms: u64, now: u64, wall: u64) -> bool {
        if now.saturating_sub(self.settled.0) >= LEAP_EVERY_MS {
            self.settled = (now, self.ahead);
        }
        let from = now.saturating_add(self.settled.1).max(wall);
        let ahead = ms.min(from.saturating_add(LEAP_MS)).saturating_sub(now);
        self.ahead = self.ahead.max(ahead);
        let Some(cur) = &mut self.current else {
            return false;
        };
        let Some(copied_at) = cur.copied_at else {
            return false;
        };
        // All of it since then, or small steps would add up unseen.
        let slow_by = self.ahead - cur.ahead;
        let mut stamp = Stamp {
            ms: copied_at.saturating_add(self.ahead),
            counter: 0,
        };
        if !cur.made_here {
            // Its own device does this better, if it is still around.
            stamp.ms = stamp.ms.min(cur.stamp.ms + slow_by);
        }
        let close = if cur.made_here { CLOSE_MS } else { STUCK_MS };
        if slow_by <= close || stamp <= cur.stamp {
            return false;
        }
        cur.stamp_anew(stamp, self.ahead);
        self.last = self.last.max(stamp);
        true
    }

    /// A stamp from elsewhere, after `observe` was told its time. If that was too
    /// far to follow, the clip counts as copied just now until we get there.
    pub fn believed(&self, stamp: Stamp, now: u64) -> Stamp {
        stamp.min(Stamp {
            ms: now.saturating_add(self.ahead),
            counter: MAX_COUNTER,
        })
    }

    /// Another device said what it holds.
    pub fn heard(&mut self, t: &Told, now: u64) {
        self.last = self.last.max(t.stamp);
        if let Some(cur) = self
            .current
            .as_mut()
            .filter(|c| c.id == t.id && t.stamp > c.stamp)
        {
            cur.stamp_anew(t.stamp, self.ahead);
            // We started after it was copied, and learn only now when that was.
            cur.copied_at = cur.copied_at.or(Some(now.saturating_sub(t.age_ms)));
        }
    }

    /// What to say we hold. A clip that is not on the clipboard doesn't count,
    /// so whoever has it will offer it again.
    pub fn told(&self, now: u64) -> Option<Told> {
        let c = self.shown()?;
        let (id, stamp, private) = (c.id, c.stamp, c.clip.is_none());
        Some(Told {
            id,
            stamp,
            age_ms: c.age_ms(now),
            private,
        })
    }

    // Copies made here

    /// The user copied something. It counts from this moment, and stays here
    /// unless `read` follows.
    pub fn notice(&mut self, g: Option<Generation>, wall: u64, now: u64, copied_at: u64) -> ClipId {
        self.observe(wall, now, wall);
        self.moved_to(g);
        self.replaced = None;
        let at = Stamp {
            ms: copied_at.saturating_add(self.ahead),
            counter: 0,
        };
        self.last = if at > self.last { at } else { self.last.next() };
        let id = new_id();
        let before = match self.reading.take() {
            Some(r) if self.is_current(&r.id) => r.before,
            _ => self.current.take(),
        };
        self.reading = Some(Reading { id, before });
        self.current = Some(Current {
            id,
            stamp: self.last,
            ahead: self.ahead,
            // It is later than all we have seen, whatever the clipboard says.
            copied_at: Some(
                copied_at
                    .max(self.last.ms.saturating_sub(self.ahead))
                    .min(now),
            ),
            made_here: true,
            marker: None,
            here_since: now,
            clip: None,
            place: Place::OnClipboard,
        });
        id
    }

    /// Whether `g`, which was just noticed, is only the end of a clip. If so,
    /// another may still come under the same generation.
    pub fn noticed(&mut self, g: Generation, empty: bool) {
        self.emptied = empty.then_some(g);
    }

    /// What was just noticed is an old clip of ours. From now on its marker
    /// names the current clip.
    pub fn fetched(&mut self, marker: ClipId) {
        if let Some(c) = &mut self.current {
            c.marker = Some(marker);
        }
    }

    /// The clipboard changed in a way that is none of our business.
    pub fn changed(&mut self, g: Generation) {
        self.moved_to(Some(g));
    }

    /// The clipboard has something else, which is not a write that we gave up.
    /// Those can't happen any more, so if one turns up later, a person has
    /// brought it back.
    fn moved_to(&mut self, g: Option<Generation>) {
        if self.generation != g {
            self.given_up.clear();
        }
        self.generation = g;
    }

    /// The clipboard changed to something with our marker on it. True if that was
    /// our own doing. Otherwise the user has fetched an old clip of ours from a
    /// clipboard history, which is a copy like any other.
    pub fn is_ours(&mut self, id: &ClipId, g: Generation) -> bool {
        // Reported only after something else has happened.
        if self.written.contains(&g) {
            return true;
        }
        let shown = self.current.as_ref().and_then(|c| c.marker);
        let ours = shown == Some(*id)
            || self.writing.as_ref().is_some_and(|(w, _)| w.id == *id)
            || self.worked_after_all(id, g);
        if ours {
            self.moved_to(Some(g));
        }
        ours
    }

    /// Whether this is a write that we had given up. Then it is what we hold.
    fn worked_after_all(&mut self, id: &ClipId, g: Generation) -> bool {
        let Some(at) = self.given_up.iter().rposition(|c| c.id == *id) else {
            return false;
        };
        let clip = self.given_up.remove(at).expect("just found");
        self.given_up.clear();
        // What we took for the clipboard's content is gone.
        self.current
            .take_if(|c| c.place == Place::OnClipboard && c.id != *id);
        self.now_shows(clip, g);
        true
    }

    /// We have put this clip on the clipboard. True if it is still wanted.
    fn now_shows(&mut self, mut clip: Current, g: Generation) -> bool {
        self.written.push_back(g);
        if self.written.len() > 16 {
            self.written.pop_front();
        }
        (clip.place, clip.marker) = (Place::OnClipboard, Some(clip.id));
        match &mut self.current {
            // It may have got a later stamp meanwhile.
            Some(c) if c.id == clip.id => {
                (c.place, c.marker, self.replaced) = (clip.place, clip.marker, None);
                true
            }
            // A later one is to follow.
            Some(c) if c.place == Place::Writing && c.rank() > clip.rank() => {
                self.replaced = Some(clip);
                false
            }
            // The user has copied something since.
            Some(c) if c.place == Place::OnClipboard => false,
            // One that we had given up can be later than what was to follow.
            _ => {
                self.replaced = None;
                self.current = Some(clip);
                true
            }
        }
    }

    /// Here is what the user copied. Returns the clip to send, or None if it
    /// has been overtaken or must stay here.
    ///
    /// `input_at` is when the user last pressed a key or clicked, if known.
    pub fn read(
        &mut self,
        id: ClipId,
        data: ClipData,
        now: u64,
        input_at: Option<u64>,
    ) -> Option<Arc<OutClip>> {
        let r = self.reading.take_if(|r| r.id == id)?;
        if !self.is_current(&id) {
            return None;
        }
        let soon = self
            .last_write
            .is_some_and(|t| now.saturating_sub(t) < ECHO_MS);
        // A clipboard manager may write our clip back, with fewer formats.
        let is_echo = |b: &Current| {
            let same = |c: &Arc<OutClip>| data.parts.iter().all(|(f, d)| c.data.get(*f) == Some(d));
            soon && b.marker.is_some() && b.clip.as_ref().is_some_and(same)
        };
        if r.before.as_ref().is_some_and(is_echo) {
            self.current = r.before;
            return None;
        }
        // Two tools rewriting clips on two devices could fight for ever. After
        // three quick rewrites, wait for the user before sending again. Somebody
        // who copies quickly also presses keys, and a tool does not.
        let by_hand = match (input_at, self.last_write) {
            (Some(input), Some(write)) => input >= write,
            _ => false,
        };
        let calm = self
            .rewrites
            .back()
            .is_none_or(|t| now.saturating_sub(*t) > CALM_MS);
        if soon && !by_hand {
            self.rewrites.push_back(now);
            while self
                .rewrites
                .front()
                .is_some_and(|t| now.saturating_sub(*t) > 10_000)
            {
                self.rewrites.pop_front();
            }
            if self.rewrites.len() >= 3 && self.breaker_since.is_none() {
                self.breaker_since = Some(now);
            }
        }
        if let Some(since) = self.breaker_since {
            if !input_at.map_or(calm, |t| t > since) {
                return None;
            }
            self.breaker_since = None;
            self.rewrites.clear();
        }
        let cur = self.current.as_mut().expect("just checked");
        let meta = ClipMeta {
            id,
            origin: self.me,
            stamp: cur.stamp,
            hash: content_hash(&data),
            parts: data
                .parts
                .iter()
                .map(|(f, b)| (*f, b.len() as u64))
                .collect(),
        };
        let out = Arc::new(OutClip { meta, data });
        cur.clip = Some(out.clone());
        Some(out)
    }

    /// The user copied `data`, and here it is already.
    pub fn local_copy(
        &mut self,
        data: ClipData,
        wall: u64,
        now: u64,
        copied_at: u64,
        input_at: Option<u64>,
    ) -> Option<Arc<OutClip>> {
        let id = self.notice(self.generation, wall, now, copied_at);
        self.read(id, data, now, input_at)
    }

    /// What was on the clipboard when we began to look, or looked again after a
    /// pause. `own` is the clip if we wrote it, and `empty` means there is none.
    /// True if we were waiting for this, so that others are waiting for us.
    pub fn found(
        &mut self,
        g: Generation,
        own: Option<ClipId>,
        empty: bool,
        wall: u64,
        now: u64,
    ) -> bool {
        let waited = self.looking_since.take().is_some();
        // If we held a clip and it is gone, somebody cleared the clipboard. That
        // counts like copying something that stays here.
        let filled = !empty && self.emptied == Some(g);
        let before = self.generation;
        self.noticed(g, empty);
        if before == Some(g) && !filled {
            return waited;
        }
        let writing = |id: ClipId| self.writing.as_ref().is_some_and(|(w, _)| w.id == id);
        let just_written = own.is_some_and(writing);
        let late = !just_written && own.is_some_and(|id| self.worked_after_all(&id, g));
        self.moved_to(Some(g));
        // For one just written, `written` is about to say so.
        if just_written || late || empty && self.still_there().is_none() {
            return waited;
        }
        match own {
            Some(id) if self.current.as_ref().is_some_and(|c| c.marker == Some(id)) => {}
            // Not a write of ours, or we would know of it. So the user has
            // fetched an old clip while nobody watched.
            Some(id) if before.is_some() && !self.written.contains(&g) => {
                self.notice(Some(g), wall, now, now);
                self.fetched(id);
            }
            // From before we started. A user may have fetched this one too, but
            // nothing tells the two apart.
            Some(id) => {
                let known = self.known.filter(|k| k.marker == id);
                let age = |k: Known| wall.saturating_sub(k.copied_ms);
                // The shared clock was at least here. Without it, the clip would
                // seem to come from the future.
                let clock = known.map_or(0, |k| k.stamp.ms.saturating_add(age(k)));
                self.observe(clock, now, wall);
                // Otherwise it could be from any time, so whatever others hold
                // is later.
                let stamp = known.map_or_else(Stamp::default, |k| self.believed(k.stamp, now));
                self.last = self.last.max(stamp);
                self.current = Some(Current {
                    id,
                    stamp,
                    ahead: clock.saturating_sub(now).min(self.ahead),
                    copied_at: known.map(|k| now.saturating_sub(age(k))),
                    made_here: false,
                    marker: Some(id),
                    here_since: now,
                    clip: None,
                    place: Place::OnClipboard,
                });
                // Somebody may have set our own clock since.
                self.observe(wall, now, wall);
            }
            // Nobody knows when the user copied it. Taking it for new means that
            // nothing older can ever replace it.
            None => _ = self.notice(Some(g), wall, now, now),
        }
        waited
    }

    /// What to pass to `recall` after a restart.
    pub fn to_remember(&self, wall: u64, now: u64) -> Option<Known> {
        if self.generation.is_none() {
            // We stop before we have seen anything, so it is as it was.
            return self.known;
        }
        let c = self.still_there()?;
        let copied_ms = wall.saturating_sub(now.saturating_sub(c.copied_at?));
        Some(Known {
            marker: c.marker?,
            stamp: c.stamp,
            copied_ms,
        })
    }
    pub fn recall(&mut self, known: Option<Known>) {
        self.known = known;
    }

    /// Somebody wants the current clip whatever its age, which is as good as
    /// copying it again now.
    pub fn copy_again(&mut self, wall: u64, now: u64) {
        let Some((old, marker)) = self.shown().and_then(|c| Some((c.clip.clone()?, c.marker)))
        else {
            return;
        };
        self.notice(self.generation, wall, now, now);
        self.reading = None;
        let cur = self.current.as_mut().expect("just made");
        let meta = ClipMeta {
            id: cur.id,
            origin: self.me,
            stamp: cur.stamp,
            ..old.meta.clone()
        };
        cur.clip = Some(Arc::new(OutClip {
            meta,
            data: old.data.clone(),
        }));
        cur.marker = marker;
    }

    pub fn breaker_tripped(&self) -> bool {
        self.breaker_since.is_some()
    }

    // Clips from other devices

    fn is_current(&self, id: &ClipId) -> bool {
        self.current.as_ref().is_some_and(|c| c.id == *id)
    }

    /// Should we take this clip? `age_ms` is how long ago it was copied.
    pub fn offer(&mut self, m: &ClipMeta, now: u64, age_ms: u64) -> Verdict {
        use wire::Refusal::{Clipboard, Older, Stale, TooLarge};
        self.last = self.last.max(m.stamp);
        if self.looking_since.is_some() {
            // It is offered again as soon as we say what we found.
            return Verdict::No(Clipboard);
        }
        if let Some(cur) = &mut self.current {
            if cur.id == m.id {
                if m.stamp > cur.stamp {
                    cur.stamp_anew(m.stamp, self.ahead);
                }
                return match cur.place {
                    Place::OnClipboard => Verdict::Have,
                    Place::Writing => Verdict::Coming,
                };
            }
            if m.rank() < cur.rank() {
                return Verdict::No(Older);
            }
        }
        if m.size() > wire::CLIP_MAX {
            return Verdict::No(TooLarge);
        }
        if age_ms > STALE_MS {
            return Verdict::No(Stale);
        }
        if let Some(cur) = self
            .current
            .as_mut()
            .filter(|c| c.place == Place::OnClipboard)
            && let Some(same) = cur.clip.as_ref().filter(|c| c.meta.hash == m.hash)
        {
            // The same content was copied again. Only its name is new.
            let data = same.data.clone();
            (cur.id, cur.stamp, cur.ahead) = (m.id, m.stamp, self.ahead);
            cur.copied_at = Some(now.saturating_sub(age_ms));
            cur.made_here = false;
            cur.clip = Some(Arc::new(OutClip {
                meta: m.clone(),
                data,
            }));
            return Verdict::Have;
        }
        Verdict::Take
    }

    /// All of a clip is here. If the verdict is `Take` it is now the current
    /// one, and has to be written.
    pub fn accept(&mut self, m: ClipMeta, data: ClipData, now: u64, age_ms: u64) -> Verdict {
        let verdict = self.offer(&m, now, age_ms);
        if verdict == Verdict::Take {
            // One that never got there doesn't count.
            if let Some(there) = self.current.take_if(|c| c.place == Place::OnClipboard) {
                self.replaced = Some(there);
            }
            self.current = Some(Current {
                id: m.id,
                stamp: m.stamp,
                ahead: self.ahead,
                copied_at: Some(now.saturating_sub(age_ms)),
                made_here: false,
                marker: None,
                here_since: now,
                clip: Some(Arc::new(OutClip { meta: m, data })),
                place: Place::Writing,
            });
        }
        verdict
    }

    /// Call right before writing `id`. Gives the generation it may replace, or
    /// None if it is no longer wanted.
    pub fn begin_write(&mut self, id: &ClipId) -> Option<Generation> {
        let wanted = |c: &&Current| c.id == *id && c.place == Place::Writing;
        let clip = self.current.as_ref().filter(wanted)?;
        let over = self.generation.filter(|_| self.looking_since.is_none())?;
        self.writing = Some((clip.clone(), over));
        Some(over)
    }

    /// The clipboard has it. False if the user has copied something since.
    pub fn written(&mut self, id: ClipId, g: Generation, now: u64) -> bool {
        self.last_write = Some(now);
        let Some((clip, over)) = self.writing.take_if(|(w, _)| w.id == id) else {
            return false;
        };
        // Otherwise we already know of something later.
        if Some(over) == self.generation {
            self.moved_to(Some(g));
        }
        self.now_shows(clip, g)
    }

    pub fn not_written(&mut self, id: &ClipId) {
        self.writing.take_if(|(w, _)| w.id == *id);
        let gone = |c: &mut Current| c.id == *id && c.place == Place::Writing;
        if self.current.take_if(gone).is_some() {
            self.current = self.replaced.take();
        }
    }

    /// It was tried and went wrong, or nobody could say how it went.
    pub fn gave_up(&mut self, id: &ClipId) {
        if let Some((clip, _)) = self.writing.take_if(|(w, _)| w.id == *id) {
            for c in &mut self.given_up {
                c.clip = None;
            }
            self.given_up.push_back(clip);
            if self.given_up.len() > 8 {
                self.given_up.pop_front();
            }
        }
        self.not_written(id);
    }
}

pub fn new_id() -> ClipId {
    let mut b = [0; 16];
    getrandom::fill(&mut b).expect("the system has randomness");
    ClipId(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wire::Refusal;

    const HOUR: u64 = 3_600_000;

    fn dev(n: u8) -> DeviceId {
        DeviceId([n; 32])
    }
    fn t(s: &str) -> ClipData {
        ClipData::text(s)
    }
    /// It has just looked at an empty clipboard.
    fn fresh(n: u8) -> SyncState {
        let mut s = SyncState::new(dev(n));
        s.found(Generation(0), None, true, 0, 0);
        s
    }
    /// Copies by hand on a device whose clock is `skew` ahead.
    fn copy_at(s: &mut SyncState, text: &str, now: u64, skew: u64) -> Arc<OutClip> {
        s.local_copy(t(text), now + skew, now, now, Some(now))
            .expect("a new copy")
    }
    fn copy(s: &mut SyncState, text: &str, now: u64) -> Arc<OutClip> {
        copy_at(s, text, now, 0)
    }
    /// The whole way onto the clipboard.
    fn give(to: &mut SyncState, c: &OutClip, now: u64) -> Verdict {
        let v = to.accept(c.meta.clone(), c.data.clone(), now, 0);
        if v == Verdict::Take {
            let over = to.begin_write(&c.meta.id).expect("wanted");
            assert!(to.written(c.meta.id, Generation(over.0 + 1), now));
        }
        v
    }
    fn holds(s: &SyncState) -> ClipId {
        s.current.as_ref().unwrap().id
    }

    /// Whatever somebody copied or cleared while nobody watched comes first.
    #[test]
    fn nothing_is_taken_or_given_before_we_have_looked() {
        let wait = Verdict::No(Refusal::Clipboard);
        let theirs = copy(&mut fresh(1), "older", 5);
        let take =
            |s: &mut SyncState, now| s.accept(theirs.meta.clone(), theirs.data.clone(), now, 0);
        for (there, verdict) in [
            (Some("newer"), Verdict::No(Refusal::Older)),
            (None, Verdict::Take),
        ] {
            let mut s = SyncState::new(dev(2));
            assert_eq!(take(&mut s, 10), wait);
            assert!(s.is_looking(10) && !s.is_looking(LOOKING_MS));
            assert!(s.found(Generation(3), None, there.is_none(), 20, 20));
            assert!(!s.is_looking(20));
            assert_eq!(take(&mut s, 30), verdict, "{there:?}");
        }
        // After a pause it is the same.
        let mut s = fresh(2);
        copy(&mut s, "one-time code", 5);
        s.changed(Generation(1));
        let known = s.to_remember(6, 6);
        s.look_again(6);
        assert!(s.told(6).is_none() && s.shown().is_none());
        assert_eq!(s.to_remember(6, 6), known);
        s.copy_again(7, 7);
        // It has been cleared.
        assert!(s.found(Generation(2), None, true, 8, 8));
        assert!(s.told(8).unwrap().private);
        assert_eq!(take(&mut s, 9), Verdict::No(Refusal::Older));
        // Nothing says that others are waiting for this.
        assert!(!s.found(Generation(3), None, false, 9, 9));
    }

    #[test]
    fn a_write_waits_for_a_look() {
        let mut s = fresh(2);
        let c = copy(&mut fresh(1), "x", 5);
        assert_eq!(
            s.accept(c.meta.clone(), c.data.clone(), 6, 0),
            Verdict::Take
        );
        s.look_again(6);
        assert_eq!(s.begin_write(&c.meta.id), None);
        s.found(Generation(4), None, true, 7, 7);
        assert_eq!(s.begin_write(&c.meta.id), Some(Generation(4)));
        // Found before the write has returned.
        s.look_again(7);
        s.found(Generation(5), Some(c.meta.id), false, 8, 8);
        assert!(s.written(c.meta.id, Generation(5), 9));
        assert_eq!(s.told(9).unwrap().rank(), c.meta.rank());
    }

    /// Only a clip that was there before the first look could be from any time.
    #[test]
    fn an_old_clip_fetched_during_a_pause_is_a_copy() {
        let (mut a, mut b) = (fresh(1), fresh(2));
        let old = copy(&mut a, "old", 1000);
        give(&mut b, &old, 1000);
        let other = copy(&mut a, "other", 2000);
        give(&mut b, &other, 2000);
        let third = copy(&mut a, "third", 3000);
        b.look_again(5000);
        b.found(Generation(9), Some(old.meta.id), false, 5000, 5000);
        let older = Verdict::No(Refusal::Older);
        assert_eq!(b.offer(&third.meta, 5000, 0), older);
        // Seen again it is no news, and after a restart it is still known.
        assert!(b.is_ours(&old.meta.id, Generation(10)));
        let known = b.to_remember(6000, 6000);
        let mut b = SyncState::new(dev(2));
        b.recall(known);
        b.found(Generation(10), Some(old.meta.id), false, 7000, 7000);
        assert_eq!(b.offer(&third.meta, 7000, 0), older);
        // The one we wrote last is no copy.
        let last = copy(&mut a, "last", 8000);
        give(&mut b, &last, 8000);
        b.look_again(9000);
        b.found(Generation(12), Some(last.meta.id), false, 9000, 9000);
        assert_eq!(b.told(9000).unwrap().rank(), last.meta.rank());
    }

    /// The clipboard still shows the one before, so that is what we hold.
    #[test]
    fn a_failed_write_changes_nothing() {
        let (mut a, mut b) = (fresh(1), fresh(2));
        let [first, second, third] = [1, 2, 3].map(|n| copy(&mut a, &n.to_string(), n * 1000));
        give(&mut b, &first, 3000);
        let known = b.to_remember(3000, 3000);
        // The third overtakes the second, and neither gets there.
        for c in [&second, &third] {
            b.accept(c.meta.clone(), c.data.clone(), 3000, 0);
            assert_eq!((b.told(3000), b.to_remember(3000, 3000)), (None, known));
        }
        b.not_written(&second.meta.id);
        b.begin_write(&third.meta.id).unwrap();
        b.gave_up(&third.meta.id);
        assert_eq!(b.told(3000).unwrap().rank(), first.meta.rank());
        assert_eq!(b.offer(&second.meta, 3000, 0), Verdict::Take);
        // The second is being written as the third arrives, which then fails.
        b.accept(second.meta.clone(), second.data.clone(), 3000, 0);
        let over = b.begin_write(&second.meta.id).unwrap();
        b.accept(third.meta.clone(), third.data.clone(), 3000, 0);
        assert!(!b.written(second.meta.id, Generation(over.0 + 1), 3000));
        b.begin_write(&third.meta.id).unwrap();
        b.gave_up(&third.meta.id);
        assert_eq!(b.told(3000).unwrap().rank(), second.meta.rank());
    }

    /// We gave up on a write, and then it turns out to have worked.
    #[test]
    fn a_write_that_worked_after_all_is_no_copy() {
        for paused in [false, true] {
            let (mut a, mut b) = (fresh(1), fresh(2));
            let c = copy(&mut a, "x", 1000);
            b.accept(c.meta.clone(), c.data.clone(), 1000, 0);
            b.begin_write(&c.meta.id).unwrap();
            b.gave_up(&c.meta.id);
            assert_eq!(b.told(1000), None);
            if paused {
                b.look_again(3000);
                b.found(Generation(1), Some(c.meta.id), false, 3000, 3000);
            } else {
                assert!(b.is_ours(&c.meta.id, Generation(1)));
            }
            assert_eq!(b.told(3000).unwrap().rank(), c.meta.rank());
            assert_eq!(b.offer(&c.meta, 3000, 0), Verdict::Have);
            let next = copy(&mut a, "y", 2000);
            assert_eq!(b.offer(&next.meta, 3000, 0), Verdict::Take);
            // From now on it takes a person to bring it back.
            copy(&mut b, "z", 4000);
            assert!(!b.is_ours(&c.meta.id, Generation(5)));
        }
        // Meanwhile something older was on its way.
        let (mut a, mut b) = (fresh(1), fresh(2));
        let [older, c] = [1, 2].map(|n| copy(&mut a, &n.to_string(), n * 1000));
        b.accept(c.meta.clone(), c.data.clone(), 2000, 0);
        b.begin_write(&c.meta.id).unwrap();
        b.gave_up(&c.meta.id);
        b.accept(older.meta.clone(), older.data.clone(), 2000, 1000);
        assert!(b.is_ours(&c.meta.id, Generation(1)));
        assert_eq!(b.begin_write(&older.meta.id), None);
        assert_eq!(b.told(3000).unwrap().rank(), c.meta.rank());
        // Something else was copied before it turned up.
        let (mut a, mut b) = (fresh(1), fresh(2));
        let c = copy(&mut a, "x", 1000);
        b.accept(c.meta.clone(), c.data.clone(), 1000, 0);
        b.begin_write(&c.meta.id).unwrap();
        b.gave_up(&c.meta.id);
        b.notice(Some(Generation(4)), 2000, 2000, 2000);
        assert!(!b.is_ours(&c.meta.id, Generation(5)));
    }

    /// It worked the second time, so it is no longer one that failed.
    #[test]
    fn a_clip_that_failed_at_first_can_be_fetched() {
        for heard_first in [false, true] {
            for paused in [false, true] {
                let (mut a, mut b) = (fresh(1), fresh(2));
                let c = copy(&mut a, "x", 1000);
                b.accept(c.meta.clone(), c.data.clone(), 1000, 0);
                b.begin_write(&c.meta.id).unwrap();
                b.gave_up(&c.meta.id);
                b.accept(c.meta.clone(), c.data.clone(), 2000, 1000);
                let over = b.begin_write(&c.meta.id).unwrap();
                let g = Generation(over.0 + 1);
                if heard_first {
                    assert!(b.is_ours(&c.meta.id, g));
                }
                assert!(b.written(c.meta.id, g, 2000));
                give(&mut b, &copy(&mut a, "y", 3000), 3000);
                // The user brings it back from a clipboard history.
                if paused {
                    b.look_again(4000);
                    b.found(Generation(9), Some(c.meta.id), false, 5000, 5000);
                    let older = copy(&mut a, "z", 4500);
                    let no = Verdict::No(wire::Refusal::Older);
                    assert_eq!(b.offer(&older.meta, 5000, 500), no);
                } else {
                    assert!(!b.is_ours(&c.meta.id, Generation(9)));
                }
            }
        }
    }

    /// An app clears the clipboard, and writes to it only during a pause.
    #[test]
    fn what_fills_an_empty_clipboard_during_a_pause_is_a_copy() {
        for noticed in [false, true] {
            let mut b = fresh(2);
            if noticed {
                b.notice(Some(Generation(3)), 1000, 1000, 1000);
                b.noticed(Generation(3), true);
            } else {
                b.found(Generation(3), None, true, 1000, 1000);
            }
            let theirs = copy(&mut fresh(1), "older", 2000);
            b.look_again(5000);
            b.found(Generation(3), None, false, 5000, 5000);
            let older = Verdict::No(Refusal::Older);
            assert_eq!(b.offer(&theirs.meta, 5000, 0), older, "{noticed}");
            // The next pause finds what we know already.
            let theirs = copy(&mut fresh(1), "newer", 6000);
            b.look_again(8000);
            b.found(Generation(3), None, false, 8000, 8000);
            assert_ne!(b.offer(&theirs.meta, 8000, 0), older, "{noticed}");
        }
    }

    /// It never got as far as looking, so what it knew still holds.
    #[test]
    fn a_very_short_run_forgets_nothing() {
        let mut s = fresh(2);
        give(&mut s, &copy(&mut fresh(1), "x", 5), 6);
        let known = s.to_remember(7, 7);
        assert!(known.is_some());
        let mut s = SyncState::new(dev(2));
        s.recall(known);
        assert_eq!(s.to_remember(8, 8), known);
    }

    #[test]
    fn every_copy_is_a_new_one() {
        let mut s = fresh(1);
        let ids = ["a", "a", "b", "a"].map(|x| copy(&mut s, x, 5).meta.rank());
        assert!(ids.is_sorted_by(|a, b| a < b));
    }

    #[test]
    fn the_later_stamp_wins_in_whatever_order_clips_arrive() {
        let mut from = [fresh(1), fresh(2), fresh(3)];
        // Two of them at the same instant.
        let clips: Vec<_> = [500, 500, 400]
            .iter()
            .zip(&mut from)
            .map(|(at, s)| copy(s, "x", *at))
            .collect();
        let last = clips.iter().max_by_key(|c| c.meta.rank()).unwrap().meta.id;
        for order in [
            [0, 1, 2],
            [2, 1, 0],
            [1, 0, 2],
            [1, 2, 0],
            [0, 2, 1],
            [2, 0, 1],
        ] {
            let mut s = fresh(9);
            for i in order {
                give(&mut s, &clips[i], 600);
                give(&mut s, &clips[order[0]], 600);
            }
            assert_eq!(holds(&s), last);
        }
    }

    #[test]
    fn a_copy_after_seeing_a_clip_beats_it_whatever_the_clocks_say() {
        let (mut ahead, mut behind) = (fresh(9), fresh(1));
        let c = copy_at(&mut ahead, "from the future", 1000, HOUR);
        assert_eq!(give(&mut behind, &c, 1000), Verdict::Take);
        let d = copy(&mut behind, "mine", 1001);
        assert!(d.meta.stamp > c.meta.stamp);
        assert_eq!(give(&mut ahead, &d, 1002), Verdict::Take);
    }

    #[test]
    fn learning_the_time_puts_copies_in_the_order_they_were_made() {
        // Alone, one of them with a clock an hour ahead. That one copied first.
        let (mut ahead, mut right) = (fresh(1), fresh(2));
        let first = copy_at(&mut ahead, "first", 1000, HOUR);
        let second = copy(&mut right, "second", 9000);
        assert!(second.meta.stamp < first.meta.stamp);
        assert!(!ahead.observe(right.clock_ms(20_000), 20_000, 20_000 + HOUR));
        assert!(right.observe(ahead.clock_ms(20_000), 20_000, 20_000));
        let second = right.current.as_ref().unwrap().clip.clone().unwrap();
        assert_eq!(second.meta.stamp.ms, 9000 + HOUR);
        assert_eq!(
            give(&mut right, &first, 20_000),
            Verdict::No(Refusal::Older)
        );
        assert_eq!(give(&mut ahead, &second, 20_000), Verdict::Take);
        // The clocks now run together, without another word.
        let a = copy_at(&mut ahead, "third", 500_000, HOUR);
        assert!(copy(&mut right, "fourth", 500_100).meta.stamp > a.meta.stamp);
    }

    #[test]
    fn small_differences_between_clocks_move_nothing() {
        let mut s = fresh(1);
        let c = copy(&mut s, "x", 1000);
        assert!(!s.observe(2000 + 90, 2000, 2000));
        assert_eq!(s.current.as_ref().unwrap().stamp, c.meta.stamp);
        // A little more is no longer the time that a message takes.
        assert!(s.observe(2000 + 110, 2000, 2000));
        assert_eq!(s.current.as_ref().unwrap().stamp.ms, 1000 + 110);
    }

    /// Messages can be stuck for seconds, so a small correction says little about
    /// a clip from elsewhere. Moving that one could put it after a later copy.
    #[test]
    fn a_clip_from_elsewhere_moves_only_when_our_clock_was_clearly_wrong() {
        let [mut from, mut to, mut other] = [1, 2, 3].map(fresh);
        let first = copy_at(&mut from, "first", 10_000, HOUR);
        // Our clock learns of the hour from a message that took three seconds,
        // and so did the clip.
        to.observe(HOUR + 10_000, 13_000, 13_000);
        give(&mut to, &first, 13_000);
        let second = copy_at(&mut other, "second", 11_000, HOUR);
        assert!(!to.observe(HOUR + 13_000, 13_000, 13_000));
        assert_eq!(give(&mut to, &second, 13_100), Verdict::Take);
    }

    #[test]
    fn small_corrections_do_not_add_up() {
        // Four seconds at a time, we learn that our clock is 20 s slow. The device
        // the clip came from has gone and can't say so.
        let [mut from, mut us, mut far] = [1, 2, 3].map(fresh);
        let earlier = copy_at(&mut far, "earlier", 1000, 20_000);
        give(&mut us, &copy(&mut from, "later", 9000), 9000);
        for i in 1..=5 {
            us.observe(10_000 + i * 4000, 10_000, 10_000);
        }
        assert_eq!(give(&mut us, &earlier, 10_000), Verdict::No(Refusal::Older));
        // The same for our own copies, which move by less.
        let mut us = fresh(2);
        copy(&mut us, "mine", 9000);
        for i in 1..=9 {
            us.observe(10_000 + i * 90, 10_000, 10_000);
        }
        let stamp = us.current.as_ref().unwrap().stamp.ms;
        assert!(9000 + 9 * 90 - stamp <= CLOSE_MS, "{stamp}");
    }

    #[test]
    fn a_clip_we_hold_is_not_written_again() {
        let (mut a, mut b) = (fresh(1), fresh(2));
        let c = copy(&mut a, "x", 1);
        assert_eq!(
            b.accept(c.meta.clone(), c.data.clone(), 1, 0),
            Verdict::Take
        );
        assert_eq!(b.offer(&c.meta, 1, 0), Verdict::Coming);
        b.begin_write(&c.meta.id).unwrap();
        b.written(c.meta.id, Generation(4), 1);
        assert_eq!(b.offer(&c.meta, 1, 0), Verdict::Have);
        // With a later stamp, that is what we hold from now on.
        let mut later = c.meta.clone();
        later.stamp.ms = 500;
        assert_eq!(b.offer(&later, 1, 0), Verdict::Have);
        assert_eq!(b.told(1).unwrap().stamp.ms, 500);
        assert_eq!(b.offer(&c.meta, 1, 0), Verdict::Have);
        assert_eq!(b.told(1).unwrap().stamp.ms, 500);
        // Our own clip coming back is a repeat too.
        assert_eq!(a.offer(&c.meta, 1, 0), Verdict::Have);
        // Once something else is there, nothing may claim that it still is.
        copy(&mut b, "y", 600);
        assert_eq!(b.offer(&later, 600, 0), Verdict::No(Refusal::Older));
        later.stamp.ms = 700;
        assert_eq!(b.offer(&later, 700, 0), Verdict::Take);
    }

    #[test]
    fn copying_the_same_again_renames_what_others_hold() {
        let (mut a, mut b) = (fresh(1), fresh(2));
        give(&mut b, &copy(&mut a, "x", 1), 1);
        let again = copy(&mut a, "x", 400_000);
        assert_eq!(b.offer(&again.meta, 400_000, 0), Verdict::Have);
        let told = b.told(400_000).unwrap();
        assert_eq!((told.rank(), told.age_ms), (again.meta.rank(), 0));
        // Not if ours never reached the clipboard, which shows the last one still.
        let third = copy(&mut a, "y", 400_001);
        assert_eq!(
            b.accept(third.meta.clone(), third.data.clone(), 400_001, 0),
            Verdict::Take
        );
        b.not_written(&third.meta.id);
        assert_eq!(b.told(400_001).unwrap().rank(), again.meta.rank());
        let fourth = copy(&mut a, "y", 400_002);
        assert_eq!(b.offer(&fourth.meta, 400_002, 0), Verdict::Take);
        assert_eq!(b.offer(&third.meta, 400_002, 0), Verdict::Take);
    }

    #[test]
    fn stale_clips_are_refused() {
        let (mut a, mut b) = (fresh(1), fresh(2));
        let c = copy(&mut a, "x", 1);
        assert_eq!(b.offer(&c.meta, 1, STALE_MS), Verdict::Take);
        assert_eq!(
            b.offer(&c.meta, 1, STALE_MS + 1),
            Verdict::No(Refusal::Stale)
        );
    }

    #[test]
    fn a_copy_counts_from_when_it_was_noticed() {
        let (mut a, mut b) = (fresh(1), fresh(2));
        let id = b.notice(Some(Generation(2)), 1000, 1000, 1000);
        assert!(b.told(1000).unwrap().private);
        let earlier = copy(&mut a, "earlier", 900);
        assert_eq!(give(&mut b, &earlier, 1100), Verdict::No(Refusal::Older));
        let later = copy(&mut a, "later", 1500);
        assert_eq!(give(&mut b, &later, 1600), Verdict::Take);
        // The app took two seconds to hand it over.
        assert!(b.read(id, t("slow"), 3000, None).is_none());
        assert_eq!(holds(&b), later.meta.id);
        // Without anything later it keeps its place.
        let id = b.notice(Some(Generation(5)), 4000, 4000, 4000);
        let slow = b.read(id, t("slow"), 6000, None).unwrap();
        assert_eq!(slow.meta.stamp.ms, 4000);
    }

    #[test]
    fn what_was_there_before_us_is_never_replaced_by_something_older() {
        let mut a = fresh(1);
        let older = copy(&mut a, "older", 1000);
        // Unknown content counts as new.
        let mut b = fresh(2);
        b.found(Generation(7), None, false, 5000, 5000);
        assert_eq!(
            b.offer(&older.meta, 6000, 5000),
            Verdict::No(Refusal::Older)
        );
        // Our own clip from before counts as old, and so does nothing at all.
        for (own, empty) in [(Some(ClipId([1; 16])), false), (None, true)] {
            let mut b = SyncState::new(dev(2));
            b.found(Generation(7), own, empty, 5000, 5000);
            assert_eq!(b.offer(&older.meta, 6000, 5000), Verdict::Take);
        }
        // But if we held a clip and now there is none, the user is rid of it.
        let mut b = fresh(2);
        let mine = copy(&mut b, "a one-time code", 2000);
        b.found(Generation(7), None, true, 5000, 5000);
        assert!(b.told(5000).unwrap().private);
        for old in [&older, &mine] {
            assert_eq!(b.offer(&old.meta, 6000, 0), Verdict::No(Refusal::Older));
        }
        // Hearing about it from others brings back what we forgot.
        let mut b = SyncState::new(dev(2));
        b.found(Generation(7), Some(older.meta.id), false, 5000, 5000);
        assert_eq!(b.told(5000).unwrap().age_ms, u64::MAX);
        b.heard(&a.told(6000).unwrap(), 6000);
        assert_eq!(b.told(6000).unwrap().rank(), older.meta.rank());
        assert_eq!(b.told(6000).unwrap().age_ms, 5000);
        // Looking again without a change in between tells us nothing new.
        let before = holds(&a);
        a.changed(Generation(3));
        a.found(Generation(3), None, false, 9000, 9000);
        assert_eq!(holds(&a), before);
    }

    #[test]
    fn a_write_replaces_only_what_we_knew_of() {
        let (mut a, mut b) = (fresh(1), fresh(2));
        b.changed(Generation(3));
        let c = copy(&mut a, "x", 1);
        b.accept(c.meta.clone(), c.data.clone(), 1, 0);
        assert_eq!(b.begin_write(&c.meta.id), Some(Generation(3)));
        // The user copies while we write, and we hear of that first.
        b.notice(Some(Generation(5)), 2, 2, 2);
        assert!(!b.written(c.meta.id, Generation(4), 3));
        assert_eq!(b.generation, Some(Generation(5)));
        assert_eq!(b.begin_write(&c.meta.id), None);
    }

    #[test]
    fn a_rewriting_tool_is_stopped_after_three_goes() {
        let (mut s, mut other) = (fresh(1), fresh(2));
        let mut sent = 0;
        for i in 0..10u64 {
            let now = 1000 + i * 100;
            give(&mut s, &copy(&mut other, &format!("in {i}"), now), now);
            // Rewritten by software: the user's last input is long ago.
            if s.local_copy(t(&format!("out {i}")), now + 5, now + 5, now + 5, Some(10))
                .is_some()
            {
                sent += 1;
            }
        }
        assert_eq!(sent, 2);
        assert!(s.breaker_tripped());
        assert!(
            s.local_copy(t("by hand"), 9000, 9000, 9000, Some(8999))
                .is_some()
        );
    }

    #[test]
    fn a_rewriting_tool_is_trusted_again_once_it_is_calm() {
        let (mut s, mut other) = (fresh(1), fresh(2));
        let mut rewrite = |s: &mut SyncState, now: u64| {
            give(s, &copy(&mut other, &format!("in {now}"), now), now);
            s.local_copy(t(&format!("out {now}")), now + 5, now + 5, now + 5, None)
        };
        for i in 0..4 {
            rewrite(&mut s, 1000 + i * 100);
        }
        // Nobody can tell whether these are by hand, and they keep coming.
        for i in 1..4 {
            assert!(rewrite(&mut s, i * 50_000).is_none());
        }
        assert!(
            s.local_copy(t("x"), 200_000, 200_000, 200_000, None)
                .is_none()
        );
        assert!(
            s.local_copy(t("x"), 210_100, 210_100, 210_100, None)
                .is_some()
        );
        assert!(!s.breaker_tripped());
    }

    #[test]
    fn quick_copies_by_hand_are_all_sent() {
        let (mut s, mut other) = (fresh(1), fresh(2));
        for i in 0..10u64 {
            let now = 1000 + i * 100;
            give(&mut s, &copy(&mut other, &format!("in {i}"), now), now);
            let at = now + 50;
            let sent = s.local_copy(t(&format!("out {i}")), at, at, at, Some(now + 40));
            give(&mut other, &sent.unwrap(), at);
        }
    }

    #[test]
    fn our_own_write_coming_back_is_not_a_copy() {
        let (mut a, mut b) = (fresh(1), fresh(2));
        let rich = t("x").with(Format::Html, "<b>x</b>");
        let c = a.local_copy(rich.clone(), 1, 1, 1, None).unwrap();
        give(&mut b, &c, 1000);
        for echo in [rich.clone(), t("x"), t("x")] {
            assert!(b.local_copy(echo, 1100, 1100, 1100, None).is_none());
            assert_eq!(holds(&b), c.meta.id);
        }
        // Two events, of which only the second could be read.
        b.notice(None, 1200, 1200, 1200);
        assert!(b.local_copy(t("x"), 1201, 1201, 1201, None).is_none());
        assert_eq!(holds(&b), c.meta.id);
        // Later on, or with other content, somebody must have copied it.
        assert!(b.local_copy(t("x"), 5000, 5000, 5000, Some(5000)).is_some());
        // What was copied here is no echo, however quick.
        assert!(a.local_copy(rich, 2, 2, 2, None).is_some());
    }

    #[test]
    fn a_clip_that_was_asked_for_is_new_again() {
        let mut s = fresh(1);
        let c = copy(&mut s, "x", 1);
        s.copy_again(HOUR, HOUR);
        let told = s.told(HOUR).unwrap();
        assert!(told.rank() > c.meta.rank() && told.id != c.meta.id && !told.private);
        assert_eq!(told.age_ms, 0);
        // A secret is not to be had this way.
        s.notice(None, HOUR, HOUR, HOUR);
        s.copy_again(HOUR, HOUR);
        assert!(s.told(HOUR).unwrap().private);
    }

    #[test]
    fn a_clip_from_a_removed_device_is_forgotten() {
        let (mut a, mut b) = (fresh(1), fresh(2));
        let c = copy(&mut a, "x", 1);
        b.accept(c.meta.clone(), c.data.clone(), 1, 0);
        b.not_written(&c.meta.id);
        assert!(b.begin_write(&c.meta.id).is_none());
        assert_eq!(b.told(1), None);
        b.copy_again(2, 2);
        assert!(b.current.is_none() && b.replaced.is_none());
    }

    #[test]
    fn a_clip_that_came_late_does_not_pass_a_newer_one() {
        // It was stuck for 2 s on its way, so we take it for younger than it is.
        // Then we learn that the clocks are 2 s ahead of what we thought.
        let (mut a, mut b) = (fresh(1), fresh(2));
        let one = copy(&mut a, "one", 10_000);
        b.observe(10_000, 12_000, 10_000);
        give(&mut b, &one, 12_000);
        let two = copy(&mut a, "two", 11_900);
        b.observe(a.clock_ms(12_100), 12_100, 10_100);
        assert_eq!(give(&mut b, &two, 12_100), Verdict::Take);
        // An hour is no delay. The clip came from a device with a slow clock,
        // and its own device may be gone. It is still the later copy.
        let (mut slow, mut right) = (fresh(3), fresh(4));
        let earlier = copy_at(&mut right, "earlier", 1000, HOUR);
        let later = copy(&mut slow, "later", 9000);
        let mut c = fresh(5);
        c.observe(9000, 9000, 9000);
        give(&mut c, &later, 9000);
        assert!(c.observe(right.clock_ms(10_000), 10_000, 10_000));
        assert_eq!(give(&mut c, &earlier, 10_000), Verdict::No(Refusal::Older));
        let later = c.current.as_ref().unwrap().clip.clone().unwrap();
        assert_eq!(give(&mut right, &later, 10_000), Verdict::Take);
    }

    #[test]
    fn a_clip_we_wrote_is_known_again_after_a_restart() {
        let (mut a, mut b) = (fresh(1), fresh(2));
        let older = copy(&mut a, "older", 1000);
        let newer = copy(&mut a, "newer", 5000);
        give(&mut b, &newer, 5000);
        // By now it has another name, and the clipboard still shows the first.
        let again = copy(&mut a, "newer", 6000);
        assert_eq!(give(&mut b, &again, 6000), Verdict::Have);
        let known = b.to_remember(8000, 8000);
        let started = |known| {
            let mut b = SyncState::new(dev(2));
            b.recall(known);
            // The computer restarted as well, so the boot clock did.
            b.found(Generation(1), Some(newer.meta.id), false, 9000, 70);
            b
        };
        let mut back = started(known);
        assert_eq!(back.told(70).unwrap().stamp, again.meta.stamp);
        assert_eq!(back.offer(&older.meta, 80, 0), Verdict::No(Refusal::Older));
        // The shared clock was an hour ahead. It must not go back, or a clip
        // from before the restart would beat what is copied now.
        let mut fast = fresh(3);
        give(&mut fast, &copy_at(&mut a, "newer", 7000, HOUR), 7000);
        let mut b = SyncState::new(dev(3));
        b.recall(fast.to_remember(8000, 8000));
        b.found(
            Generation(1),
            fast.current.as_ref().unwrap().marker,
            false,
            9000,
            70,
        );
        assert_eq!(b.clock_ms(70), 9000 + HOUR);
        // Our own clock was an hour slow, and is put right before the restart.
        // The clip moves along, as it would have without one.
        let mut slow = fresh(3);
        let clip = copy(&mut fresh(4), "newest", 9000);
        give(&mut slow, &clip, 9000);
        let mut b = SyncState::new(dev(3));
        b.recall(slow.to_remember(10_000 + HOUR, 10_000));
        b.found(Generation(1), Some(clip.meta.id), false, 11_000 + HOUR, 70);
        assert_eq!(b.told(70).unwrap().stamp.ms, clip.meta.stamp.ms + HOUR);
        // Without a note, or with one about another clip, we know nothing.
        let other = Known {
            marker: ClipId([9; 16]),
            ..known.unwrap()
        };
        for known in [None, Some(other)] {
            assert_eq!(started(known).offer(&older.meta, 80, 0), Verdict::Take);
        }
        // What the user copied has no marker, and nothing is noted.
        copy(&mut b, "mine", 9000);
        assert_eq!(b.to_remember(9000, 9000), None);
    }

    #[test]
    fn our_marker_on_the_clipboard_is_ours_only_while_it_should_be() {
        let (mut a, mut b) = (fresh(1), fresh(2));
        let (x, y) = (copy(&mut a, "x", 1), copy(&mut a, "y", 2));
        // Reported before the write returns,
        b.accept(x.meta.clone(), x.data.clone(), 3, 0);
        b.begin_write(&x.meta.id).unwrap();
        assert!(b.is_ours(&x.meta.id, Generation(1)));
        assert!(b.written(x.meta.id, Generation(1), 3));
        // and long after, when the next clip is there. That must not look like
        // the state to write over.
        give(&mut b, &y, 4);
        assert!(b.is_ours(&x.meta.id, Generation(1)));
        assert_eq!(b.generation, Some(Generation(2)));
        // A clipboard history that puts ours back, marker and all, is the user
        // choosing it. The current one again is nothing new.
        assert!(!b.is_ours(&x.meta.id, Generation(3)));
        assert!(b.is_ours(&y.meta.id, Generation(4)));
        assert_eq!(b.generation, Some(Generation(4)));
    }

    #[test]
    fn a_wild_clock_is_followed_in_leaps() {
        const NOW: u64 = 60 * YEAR_MS;
        let mut s = fresh(1);
        // However often it is said, it counts once in five seconds.
        for i in 0..1000 {
            s.observe(u64::MAX, NOW + i, NOW);
        }
        assert_eq!(s.clock_ms(NOW + 999), NOW + LEAP_MS + 999);
        s.observe(u64::MAX, NOW + LEAP_EVERY_MS, NOW);
        assert_eq!(
            s.clock_ms(NOW + LEAP_EVERY_MS),
            NOW + 2 * LEAP_MS + LEAP_EVERY_MS
        );
        // At that rate the numbers last for most of a year.
        const { assert!(u64::MAX / LEAP_MS * LEAP_EVERY_MS > YEAR_MS / 10 * 9) };
        // Our own clock may say what it likes.
        s.observe(NOW + 9 * LEAP_MS, NOW, NOW + 9 * LEAP_MS);
        assert_eq!(s.clock_ms(NOW), NOW + 9 * LEAP_MS);
    }

    /// One device follows a made-up clock and tells another, which is a little
    /// behind and can't follow as far.
    #[test]
    fn devices_taken_to_different_places_meet_again() {
        const WALL: u64 = 60 * YEAR_MS;
        for behind in [1, 500, HOUR, 300 * 24 * HOUR] {
            let (mut a, mut b) = (fresh(1), fresh(2));
            a.observe(WALL, 50_000, WALL);
            a.observe(WALL + LEAP_MS, 50_000, WALL);
            let first = a
                .local_copy(t("first"), WALL, 50_000, 50_000, None)
                .unwrap();
            // As it reaches the other.
            let mut clip = (*first).clone();
            b.observe(clip.meta.stamp.ms, 50_000, WALL - behind);
            clip.meta.stamp = b.believed(clip.meta.stamp, 50_000);
            assert_eq!(give(&mut b, &clip, 50_000), Verdict::Take);
            assert_eq!(first.meta.stamp.ms - clip.meta.stamp.ms, behind);
            // Later than what `b` was given, but perhaps not by the clock of `a`.
            b.local_copy(t("second"), WALL - behind, 50_020, 50_020, None)
                .unwrap();
            let later = 50_000 + LEAP_EVERY_MS;
            b.observe(a.clock_ms(later), later, WALL - behind);
            assert!(a.clock_ms(later) - b.clock_ms(later) <= CLOSE_MS);
            let second = b.current.as_ref().unwrap().clip.clone().unwrap();
            assert_eq!(give(&mut a, &second, later), Verdict::Take, "{behind}");
        }
    }

    #[test]
    fn only_a_wild_counter_is_absurd() {
        let mut s = fresh(1);
        let mut c = copy(&mut s, "x", 5).meta.to_wire(0, None);
        for (ms, counter, fine) in [
            (5, 0, true),
            (5, MAX_COUNTER, true),
            (u64::MAX, 0, true),
            (5, MAX_COUNTER + 1, false),
        ] {
            (c.stamp_ms, c.stamp_counter) = (ms, counter);
            assert_eq!(ClipMeta::from_wire(&c).is_some(), fine, "{ms} {counter}");
            let told = Told {
                id: new_id(),
                stamp: Stamp { ms, counter },
                age_ms: 0,
                private: true,
            };
            assert_eq!(
                Told::from_wire(&Told::to_wire(Some(told), false, false)).is_some(),
                fine
            );
        }
        assert_eq!(Told::from_wire(&Told::to_wire(None, false, false)), None);
        // Even the last stamp there is can be beaten.
        s.observe(u64::MAX, 5, 5);
        let last = Stamp {
            ms: u64::MAX,
            counter: MAX_COUNTER,
        };
        let stamp = s.believed(last, 5);
        s.heard(
            &Told {
                id: new_id(),
                stamp,
                age_ms: 0,
                private: true,
            },
            5,
        );
        assert!(copy(&mut s, "y", 6).meta.stamp > stamp);
    }

    #[test]
    fn a_full_counter_carries_over() {
        let mut a = fresh(1);
        let stamp = Stamp {
            ms: 100,
            counter: MAX_COUNTER,
        };
        a.heard(
            &Told {
                id: new_id(),
                stamp,
                age_ms: 0,
                private: true,
            },
            5,
        );
        let c = copy(&mut a, "x", 5).meta.to_wire(0, None);
        assert_eq!((c.stamp_ms, c.stamp_counter), (101, 0));
        assert!(ClipMeta::from_wire(&c).is_some());
    }

    #[test]
    fn damaged_content_is_refused() {
        let mut s = fresh(1);
        let c = copy(&mut s, "hello", 5);
        assert!(c.meta.assemble(Bytes::from_static(b"hello")).is_some());
        assert!(c.meta.assemble(Bytes::from_static(b"hellp")).is_none());
        assert!(c.meta.assemble(Bytes::from_static(b"hell")).is_none());
    }
}
