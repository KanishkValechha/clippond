//! What happens on the clipboard here: copies, clips fetched from a history,
//! and what a restart or a pause left behind.

use super::{
    Current, Known, Place, Reading, SyncState,
    meta::{ClipMeta, OutClip, Stamp, content_hash, new_id},
};
use clipsync_clipboard::{ClipData, ClipId, Generation};
use std::{collections::VecDeque, sync::Arc};

/// A program that writes our clip back does it within this time.
const ECHO_MS: u64 = 1000;

/// How long a program that rewrites clips must leave them alone before we trust
/// it again, on a system that can't tell when the user last did something.
const CALM_MS: u64 = 60_000;

/// This many rewrites within this time are a fight.
const MAX_QUICK_REWRITES: usize = 3;
const QUICK_MS: u64 = 10_000;

/// Two tools rewriting clips on two devices could fight for ever. After three
/// quick rewrites, this waits for the user before anything is sent again. Somebody
/// who copies quickly also presses keys, and a tool does not.
#[derive(Default)]
pub(super) struct RewriteBreaker {
    rewrites: VecDeque<u64>,
    tripped_at: Option<u64>,
}

impl RewriteBreaker {
    /// Whether a copy made just now has to stay here.
    fn holds_back(&mut self, now: u64, last_write: Option<u64>, input_at: Option<u64>) -> bool {
        let by_hand = match (input_at, last_write) {
            (Some(input), Some(write)) => input >= write,
            _ => false,
        };
        let older_than = |t: &u64, ms| now.saturating_sub(*t) > ms;
        let calm = self.rewrites.back().is_none_or(|t| older_than(t, CALM_MS));
        if is_just_after(last_write, now) && !by_hand {
            self.rewrites.push_back(now);
            while self
                .rewrites
                .front()
                .is_some_and(|t| older_than(t, QUICK_MS))
            {
                self.rewrites.pop_front();
            }
            if self.rewrites.len() >= MAX_QUICK_REWRITES {
                self.tripped_at.get_or_insert(now);
            }
        }
        if let Some(since) = self.tripped_at {
            if !input_at.map_or(calm, |t| t > since) {
                return true;
            }
            *self = Self::default();
        }
        false
    }
}

fn is_just_after(write: Option<u64>, now: u64) -> bool {
    write.is_some_and(|t| now.saturating_sub(t) < ECHO_MS)
}

impl SyncState {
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
        if r.before
            .as_ref()
            .is_some_and(|b| self.is_echo(b, &data, now))
        {
            self.current = r.before;
            return None;
        }
        if self.breaker.holds_back(now, self.last_write, input_at) {
            return None;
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

    /// Whether a clipboard manager only wrote our clip back, perhaps with fewer
    /// formats.
    fn is_echo(&self, before: &Current, data: &ClipData, now: u64) -> bool {
        let same = |c: &Arc<OutClip>| data.parts.iter().all(|(f, d)| c.data.get(*f) == Some(d));
        is_just_after(self.last_write, now)
            && before.marker.is_some()
            && before.clip.as_ref().is_some_and(same)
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
            Some(id) => self.found_from_last_run(id, wall, now),
            // Nobody knows when the user copied it. Taking it for new means that
            // nothing older can ever replace it.
            None => _ = self.notice(Some(g), wall, now, now),
        }
        waited
    }

    /// The clipboard has a clip from before we started. A user may have fetched
    /// this one too, but nothing tells the two apart.
    fn found_from_last_run(&mut self, id: ClipId, wall: u64, now: u64) {
        let known = self.known.filter(|k| k.marker == id);
        let age = |k: Known| wall.saturating_sub(k.copied_ms);
        // The shared clock was at least here. Without it, the clip would seem to
        // come from the future.
        let clock = known.map_or(0, |k| k.stamp.ms.saturating_add(age(k)));
        self.observe(clock, now, wall);
        // Otherwise it could be from any time, so whatever others hold is later.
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
        self.breaker.tripped_at.is_some()
    }
}
