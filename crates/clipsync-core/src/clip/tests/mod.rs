mod clock;
mod local;
mod remote;

use super::*;
use super::{
    clock::{CLOSE_MS, LEAP_EVERY_MS, LEAP_MS, YEAR_MS},
    meta::{ClipMeta, MAX_COUNTER, OutClip, Stamp, Told, new_id},
    remote::{STALE_MS, Verdict},
};
use crate::{identity::DeviceId, wire};
use bytes::Bytes;
use clipsync_clipboard::{ClipData, ClipId, Format, Generation};
use std::sync::Arc;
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
