//! Clips from other devices, from the offer until they are on the clipboard.

use super::{
    Current, Place, SyncState,
    meta::{ClipMeta, OutClip, Rank},
};
use crate::wire;
use clippond_clipboard::{ClipData, ClipId, Generation};
use std::sync::Arc;

/// After being apart, a clip older than this never replaces a clipboard.
pub const STALE_MS: u64 = 5 * 60 * 1000;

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

impl SyncState {
    /// Takes this clip even if it is old. False if there is no need to ask for
    /// it: we want a later one, or have asked already and not `again`.
    pub fn ask_for(&mut self, clip: Rank, again: bool) -> bool {
        let ask = match self.asked_for {
            Some(before) => clip > before || (again && clip == before),
            None => true,
        };
        self.asked_for = self.asked_for.max(Some(clip));
        ask
    }

    /// Should we take this clip? `age_ms` is how long ago it was copied.
    pub fn offer(&mut self, m: &ClipMeta, now: u64, age_ms: u64) -> Verdict {
        use wire::Refusal::{Clipboard, Damaged, Older, Stale, TooLarge};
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
            // The hash covers formats and sizes too, so no content can fit this
            // offer, and there is no point in asking for it.
            if let Some(ours) = &cur.clip
                && ours.meta.hash == m.hash
                && ours.meta.parts != m.parts
            {
                return Verdict::No(Damaged);
            }
        }
        if m.size() > wire::CLIP_MAX {
            return Verdict::No(TooLarge);
        }
        if age_ms > STALE_MS && self.asked_for.is_none_or(|r| r.1 != m.id) {
            return Verdict::No(Stale);
        }
        if let Some(cur) = self
            .current
            .as_mut()
            .filter(|c| c.place == Place::OnClipboard)
            .filter(|_| !self.unwatched)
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
    pub(super) fn worked_after_all(&mut self, id: &ClipId, g: Generation) -> bool {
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
}
