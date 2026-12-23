//! The clip that all devices share, as the connections see it: what they may
//! send, and what to do with one that arrives.

use super::{Core, clipboard::WriteJob};
use crate::{
    api::Stage,
    clip::{self, ClipMeta, Current, OutClip, Stamp, Told, Verdict},
    lock,
    peer::{Peer, Receipt},
    wire::{self, Msg, Refusal},
};
use bytes::Bytes;
use clipsync_clipboard::{ClipData, ClipId};
use std::sync::Arc;

impl Core {
    /// The time by the shared clock, and what we hold, if `with_clip`.
    pub fn time_and_clip(&self, with_clip: bool) -> (u64, Option<wire::ClipState>) {
        let (now, wall) = (self.clock.boot_ms(), self.clock.wall_ms());
        let mut s = lock(&self.sync);
        s.observe(wall, now, wall);
        (
            s.clock_ms(now),
            with_clip.then(|| Told::to_wire(s.told(now), self.is_paused(), s.is_looking(now))),
        )
    }
    /// Another device told us the time. Call without holding a peer's state.
    pub fn learn_time(&self, ms: u64) {
        let (now, wall) = (self.clock.boot_ms(), self.clock.wall_ms());
        let moved = lock(&self.sync).observe(ms, now, wall);
        if moved {
            self.saver.save_clip_soon();
            // By the new time our clip may be later than what others chose.
            for p in self.all_peers() {
                p.clip_changed(self);
            }
        }
    }

    /// A stamp from another device is a time too. If it is ahead of our clock,
    /// ours is slow, or a copy made here a moment later would count as older.
    /// Call without holding a peer's state.
    pub fn accept_stamp(&self, stamp: Stamp) -> Stamp {
        self.learn_time(stamp.ms);
        lock(&self.sync).believed(stamp, self.clock.boot_ms())
    }
    pub fn learn_clip_state(&self, c: &wire::ClipState) -> Option<Told> {
        let t = Told::from_wire(c)?;
        Some(Told {
            stamp: self.accept_stamp(t.stamp),
            ..t
        })
    }

    /// What others may have: the current clip, if it is on the clipboard here
    /// and may leave.
    pub fn clip_to_share(&self) -> Option<(Current, Arc<OutClip>)> {
        let s = lock(&self.sync);
        let c = s.shown()?;
        Some((c.clone(), c.clip.clone()?))
    }

    /// `clip` ready to send, with its age at this moment.
    pub fn clip_frame(&self, clip: &OutClip) -> Bytes {
        let now = self.clock.boot_ms();
        let current = lock(&self.sync).current.clone();
        // If it has been replaced, the other side will hear of that next.
        let age = current
            .filter(|c| c.id == clip.meta.id)
            .map_or(u64::MAX, |c| c.age_ms(now));
        let inline = clip.meta.is_small().then(|| clip::join(&clip.data));
        wire::encode(Msg::Clip(clip.meta.to_wire(age, inline))).freeze()
    }

    pub fn is_receiving(&self, id: &ClipId) -> bool {
        self.all_peers()
            .iter()
            .any(|p| p.is_receiving(id, self.timings.stall))
    }

    /// The user of another device asked for our clip, however old it is.
    pub fn copy_ours_again(&self) {
        if self.is_paused() {
            return;
        }
        lock(&self.sync).copy_again(self.clock.wall_ms(), self.clock.boot_ms());
        self.clip_changed();
    }

    /// Has every connection look at what is on the clipboard now.
    pub(super) fn clip_changed(&self) {
        for p in self.all_peers() {
            p.clip_changed(self);
        }
        self.saver.save_clip_soon();
        self.dirty.notify_one();
    }

    /// Judges an announced clip, and answers if it is not needed.
    pub fn wants(&self, peer: &Peer, to: &Receipt, meta: &ClipMeta, age_ms: u64) -> bool {
        if self.is_paused() {
            peer.send_verdict(self, to, Verdict::No(Refusal::Paused));
            return false;
        }
        let verdict = lock(&self.sync).offer(meta, self.clock.boot_ms(), age_ms);
        if verdict != Verdict::Take {
            // It may have given ours a new name or stamp.
            self.saver.save_clip_soon();
            peer.send_verdict(self, to, verdict);
        }
        verdict == Verdict::Take
    }

    /// All of a clip is here. `data` is None if it did not match its hash.
    pub fn clip_arrived(
        self: &Arc<Self>,
        peer: &Arc<Peer>,
        to: Receipt,
        meta: ClipMeta,
        copied_at: u64,
        data: Option<ClipData>,
    ) {
        // Removed while it was being checked.
        if peer.gone.is_set() {
            return;
        }
        let Some(data) = data else {
            return peer.send_verdict(self, &to, Verdict::No(Refusal::Damaged));
        };
        if self.is_paused() {
            return peer.send_verdict(self, &to, Verdict::No(Refusal::Paused));
        }
        let now = self.clock.boot_ms();
        let age = now.saturating_sub(copied_at);
        // Decided under one lock, so that two arriving together can't mix.
        let verdict = lock(&self.sync).accept(meta.clone(), data, now, age);
        if verdict == Verdict::Take {
            self.trace(meta.id, Stage::Received, Some(peer.id));
            self.write_soon(WriteJob {
                meta,
                peer: peer.clone(),
                receipt: to.clone(),
            });
        }
        peer.send_verdict(self, &to, verdict);
        self.clip_changed();
    }
}
