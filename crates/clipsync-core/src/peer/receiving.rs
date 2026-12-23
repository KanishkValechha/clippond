//! Clips that the device sends, and our answers.

use super::{
    Peer,
    state::{State, TheirClip, best},
};
use crate::{
    clip::{self, ClipMeta, Stamp, Told, Verdict},
    connection::Connection,
    engine::Core,
    lock,
    wire::{self, AckKind, Msg, Refusal},
};
use bytes::BytesMut;
use clipsync_clipboard::ClipId;
use std::{sync::Arc, time::Duration};
use tokio::time::Instant;

/// What it takes to answer a clip.
#[derive(Clone)]
pub(crate) struct Receipt {
    pub conn: Arc<Connection>,
    pub id: ClipId,
    /// As it was sent. We may have taken it for an earlier one, but the sender
    /// only knows its own.
    pub stamp: Stamp,
}

impl Receipt {
    pub fn ack(&self, kind: AckKind, refusal: Refusal) -> Msg {
        Msg::Ack(wire::Ack {
            id: self.id.0.to_vec(),
            kind: kind as i32,
            refusal: refusal as i32,
            stamp_ms: self.stamp.ms,
            stamp_counter: self.stamp.counter,
        })
    }
}

/// A clip on its way in.
pub(crate) struct IncomingClip {
    pub meta: ClipMeta,
    pub receipt: Receipt,
    /// By our boot clock. It may take minutes to arrive.
    pub copied_at: u64,
    pub got: BytesMut,
    /// When the last of it came.
    pub at: Instant,
}

impl Peer {
    pub(super) fn on_clip(
        &self,
        core: &Core,
        conn: &Arc<Connection>,
        c: wire::Clip,
    ) -> Option<IncomingClip> {
        let Some(mut meta) = clip::ClipMeta::from_wire(&c) else {
            // Perhaps a format from a newer version. No reason to hang up.
            conn.send_msg(Msg::Ack(wire::Ack {
                id: c.id,
                kind: AckKind::Refused as i32,
                refusal: Refusal::Damaged as i32,
                stamp_ms: c.stamp_ms,
                stamp_counter: c.stamp_counter,
            }));
            return None;
        };
        let receipt = Receipt {
            conn: conn.clone(),
            id: meta.id,
            stamp: meta.stamp,
        };
        meta.stamp = core.accept_stamp(meta.stamp);
        let now = core.clock.boot_ms();
        let copied_at = now.saturating_sub(c.age_ms);
        {
            let mut st = self.state_if_current(conn)?;
            if st.their_clip.is_none_or(|t| t.told.rank() < meta.rank()) {
                let (id, stamp) = (meta.id, meta.stamp);
                let told = Told {
                    id,
                    stamp,
                    age_ms: c.age_ms,
                    private: false,
                };
                st.their_clip = Some(TheirClip { told, at: now });
            }
            // This connection has begun something else, or the clip got a later
            // stamp and is sent again.
            st.incoming.take_if(|(by, i)| {
                *by == conn.id || (i.meta.id == meta.id && i.meta.stamp < meta.stamp)
            });
        }
        let at = Instant::now();
        if let Some(all) = c.inline {
            return Some(IncomingClip {
                meta,
                receipt,
                copied_at,
                got: all.into(),
                at,
            });
        }
        if !core.wants(self, &receipt, &meta, c.age_ms) {
            return None;
        }
        if conn.bulk {
            // Only an address range until bytes arrive to fill it.
            let got = bytes::BytesMut::with_capacity(meta.size() as usize);
            let i = IncomingClip {
                meta,
                receipt,
                copied_at,
                got,
                at,
            };
            self.state_if_current(conn)?.incoming = Some((conn.id, i));
        } else if !core.is_receiving(&meta.id) {
            conn.send_msg(Msg::Want(wire::Want {
                id: meta.id.0.to_vec(),
            }));
        }
        None
    }

    /// Checking 10 MB takes a few milliseconds, so it gets its own thread.
    pub(super) async fn check_content(self: &Arc<Self>, core: &Arc<Core>, i: IncomingClip) {
        let IncomingClip {
            meta,
            receipt,
            copied_at,
            got,
            ..
        } = i;
        let got = got.freeze();
        let (meta, data) = if meta.is_small() {
            let data = meta.assemble(got);
            (meta, data)
        } else {
            let check = move || {
                let data = meta.assemble(got);
                (meta, data)
            };
            let Ok(done) = tokio::task::spawn_blocking(check).await else {
                return;
            };
            done
        };
        core.clip_arrived(self, receipt, meta, copied_at, data);
    }

    pub fn is_receiving(&self, id: &ClipId, stall: Duration) -> bool {
        let coming = |i: &IncomingClip| i.meta.id == *id && i.at.elapsed() < stall;
        lock(&self.state)
            .incoming
            .as_ref()
            .is_some_and(|(_, i)| coming(i))
    }

    /// Answers on the connection the clip came by, or another if it has gone.
    pub fn send_ack(&self, core: &Core, to: &Receipt, kind: AckKind, refusal: Refusal) {
        let m = to.ack(kind, refusal);
        if to.conn.is_open() {
            to.conn.send_msg(m);
        } else {
            self.send_to_best(core, m);
        }
    }

    /// Answers a clip that needs no further work.
    pub fn send_verdict(&self, core: &Core, to: &Receipt, verdict: Verdict) {
        let (kind, why) = match verdict {
            Verdict::Take | Verdict::Coming => (AckKind::Received, Refusal::None),
            Verdict::Have => (AckKind::Applied, Refusal::None),
            Verdict::No(why) => (AckKind::Refused, why),
        };
        self.send_ack(core, to, kind, why);
    }

    pub(super) fn refuse_incoming(
        &self,
        core: &Core,
        st: &State,
        by: u64,
        i: &IncomingClip,
        why: Refusal,
    ) {
        let conn = st.connections.iter().find(|c| c.id == by).cloned();
        if let Some(c) = conn.or_else(|| best(&st.connections, &[], core.timings.hedge)) {
            c.send_msg(i.receipt.ack(AckKind::Refused, why));
        }
    }
}
