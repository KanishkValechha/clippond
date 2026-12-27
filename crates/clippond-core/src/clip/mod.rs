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

mod clock;
mod local;
mod meta;
mod remote;
#[cfg(test)]
mod tests;

pub use meta::{ClipMeta, OutClip, Rank, Stamp, Told, content_hash, join, new_id};
pub use remote::{STALE_MS, Verdict};

use crate::identity::DeviceId;
use clippond_clipboard::{ClipId, Generation};
use local::RewriteBreaker;
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, sync::Arc};

/// How long to have others wait until we know what is on our clipboard. After
/// that something is wrong with it, and they should hear so.
const LOOKING_MS: u64 = 10_000;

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
    breaker: RewriteBreaker,
    /// The system doesn't tell us of every copy, so what we hold may be gone.
    pub unwatched: bool,
    /// The clip we want from another device, however old it is.
    asked_for: Option<Rank>,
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
            breaker: RewriteBreaker::default(),
            unwatched: false,
            asked_for: None,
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

    fn is_current(&self, id: &ClipId) -> bool {
        self.current.as_ref().is_some_and(|c| c.id == *id)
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

    /// The clipboard has something else, which is not a write that we gave up.
    /// Those can't happen any more, so if one turns up later, a person has
    /// brought it back.
    fn moved_to(&mut self, g: Option<Generation>) {
        if self.generation != g {
            self.given_up.clear();
        }
        self.generation = g;
    }
}
