//! The clip on its way to the device.

use super::{
    Peer, ping,
    state::{State, TheirClip, best, is_pending},
};
use crate::{
    api::{Delivery, RefusedBecause, Stage},
    clip::{self, OutClip, Rank, STALE_MS, Told},
    connection::{self, Connection},
    engine::Core,
    lock,
    net::PathClass,
    wire::{self, AckKind, Msg, Refusal},
};
use bytes::Bytes;
use clippond_clipboard::ClipData;
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::time::Instant;

/// A clip from a third device reaches the others by itself. Only if one still
/// lacks it after this long do we pass it on.
const PASS_ON_AFTER_MS: u64 = 2000;

pub(super) struct OutgoingClip {
    pub(super) clip: Arc<OutClip>,
    /// Push it without waiting to be asked.
    eager: bool,
    /// The device asked for the content.
    pub(super) wanted: bool,
    /// The device wants it although it is old.
    however_old: bool,
    /// The connections it went out on.
    pub(super) tried: Vec<u64>,
    pub(super) sent_at: Instant,
    pub(super) hedged: bool,
    pub(super) push: Option<Arc<Push>>,
}

impl OutgoingClip {
    pub(super) fn needs_push(&self) -> bool {
        let m = &self.clip.meta;
        !m.is_small() && (self.wanted || (self.eager && m.size() <= wire::PUSH_MAX))
    }
    pub(super) fn cancel_push(&mut self) {
        if let Some(p) = self.push.take() {
            p.cancelled.store(true, Relaxed);
        }
    }
}

impl Drop for OutgoingClip {
    fn drop(&mut self) {
        self.cancel_push();
    }
}

/// A large clip being written to the bulk connection.
pub(super) struct Push {
    pub(super) conn: Arc<Connection>,
    cancelled: AtomicBool,
    marks: Mutex<Marks>,
    written: AtomicBool,
}

struct Marks {
    /// Which ping follows how many bytes. Its answer proves they arrived.
    unanswered: VecDeque<(u64, u64)>,
    /// When the last answer came, or when the oldest of them was sent.
    since: Instant,
}

impl Push {
    /// Everything has arrived, or nothing more will.
    pub(super) fn is_over(&self) -> bool {
        let answered = || lock(&self.marks).unanswered.is_empty();
        !self.conn.is_open() || (self.written.load(Relaxed) && answered())
    }
    /// Since when nothing has arrived, though something should.
    pub(super) fn waiting_since(&self) -> Option<Instant> {
        let m = lock(&self.marks);
        (!m.unanswered.is_empty()).then_some(m.since)
    }
}

impl Peer {
    /// It says what it holds. `greeting` means that it has just connected or
    /// resumed, so what it answered before no longer counts.
    pub(super) fn set_their_clip(
        &self,
        core: &Core,
        st: &mut State,
        told: Option<Told>,
        greeting: bool,
        on: Option<&Arc<Connection>>,
    ) {
        let now = core.clock.boot_ms();
        if let Some(t) = &told {
            lock(&core.sync).heard(t, now);
        }
        // It has gone on to something else, so the rest will never come.
        st.incoming
            .take_if(|(_, i)| told.is_some_and(|t| t.id != i.meta.id && t.rank() > i.meta.rank()));
        st.their_clip = told.map(|told| TheirClip { told, at: now });
        if let Some(t) = told
            && core.slept_through(now, t.age_ms)
            && !core.is_paused()
            && st.has_older_clip(core, now)
            // The last answer may have been lost with the connection.
            && lock(&core.sync).ask_for(t.rank(), greeting)
        {
            self.ask(core, st, t.id.0.to_vec());
        }
        // It had something newer when it refused ours, and now perhaps it doesn't.
        // If it names nothing, the newer one is only on its way to its clipboard.
        // Offering ours again then would go round and round until it is there.
        // And if it has received ours but doesn't hold it, writing failed, and
        // saying so may have failed with the last connection.
        st.delivery.take_if(|(_, d)| match d {
            Delivery::Refused { reason } => {
                greeting || *reason == RefusedBecause::Newer && told.is_some()
            }
            Delivery::Received => greeting,
            _ => false,
        });
        self.offer_clip(core, st, on, true);
        // It should have asked for the content by now, or have all of it. Start
        // over, whatever went wrong.
        if let Some(o) = st.outgoing.as_mut().filter(|o| !o.clip.meta.is_small())
            && o.sent_at.elapsed() > core.timings.send_timeout
            && o.push.as_ref().is_none_or(|p| p.is_over())
        {
            (o.eager, o.wanted, o.push) = (false, false, None);
            o.sent_at = Instant::now();
            let again = best(&st.connections, &[], core.timings.hedge);
            self.transmit(core, st, again.as_ref());
        }
    }

    /// Sends the current clip if this device holds something older. It looks
    /// only at how things are, so calling it too often does no harm. `pass_on`
    /// allows a clip that came from a third device.
    pub(super) fn offer_clip(
        &self,
        core: &Core,
        st: &mut State,
        on: Option<&Arc<Connection>>,
        pass_on: bool,
    ) {
        use Delivery::{OnClipboard, Received, Refused, Waiting};
        let refused = |reason| Refused { reason };
        let now = core.clock.boot_ms();
        let Some((ours, clip)) = core.clip_to_share() else {
            return st.stop_sending();
        };
        let rank = ours.rank();
        st.outgoing.take_if(|o| o.clip.meta.rank() != rank);
        let was = st.delivery.filter(|(r, _)| *r == rank).map(|(_, d)| d);
        let theirs = st.their_clip.map(|t| t.told.rank());
        if theirs.is_some_and(|t| t.1 == rank.1) {
            // This may overtake its answer.
            if was.is_some_and(|d| d != OnClipboard) {
                core.trace(rank.1, Stage::Confirmed, Some(self.id));
            }
            return st.settle(rank, OnClipboard);
        }
        if matches!(was, Some(OnClipboard | Received)) {
            return;
        }
        if theirs.is_some_and(|t| t > rank) {
            return st.settle(rank, refused(RefusedBecause::Newer));
        }
        if core.is_paused() || !st.connected() || (st.looking && !st.paused) {
            // It may still be given within the five minutes.
            let late = ours.age_ms(now) > STALE_MS;
            return st.settle(
                rank,
                if late {
                    refused(RefusedBecause::TooOld)
                } else {
                    Waiting
                },
            );
        }
        if st.paused {
            return st.settle(rank, refused(RefusedBecause::Paused));
        }
        if ours.age_ms(now) > STALE_MS && !st.outgoing.as_ref().is_some_and(|o| o.however_old) {
            return st.settle(rank, refused(RefusedBecause::TooOld));
        }
        if st.outgoing.is_some()
            || matches!(was, Some(Refused { reason }) if reason != RefusedBecause::Paused)
        {
            return;
        }
        let from_here = clip.meta.origin == core.me;
        if !from_here && !(pass_on && now.saturating_sub(ours.here_since) >= PASS_ON_AFTER_MS) {
            return;
        }
        st.outgoing = Some(OutgoingClip {
            // It has had this one before if it only has a new stamp.
            eager: from_here && st.delivery.is_none_or(|(r, _)| r.1 != rank.1),
            clip,
            wanted: false,
            however_old: false,
            tried: Vec::new(),
            sent_at: Instant::now(),
            hedged: false,
            push: None,
        });
        st.delivery = Some((rank, Waiting));
        if self.transmit(core, st, on) {
            self.start_push(core, st);
        }
    }

    /// It slept while our clip was copied. The clip keeps its stamp, so it
    /// replaces nothing on any other device.
    pub(super) fn send_old_clip(&self, core: &Core, st: &mut State, id: &[u8]) {
        let Some((ours, clip)) = core.clip_to_share() else {
            return;
        };
        // Otherwise it comes by itself.
        let old = ours.age_ms(core.clock.boot_ms()) > STALE_MS;
        if ours.id.0 != id || !old || core.is_paused() {
            return;
        }
        st.delivery = Some((ours.rank(), Delivery::Waiting));
        st.outgoing = Some(OutgoingClip {
            clip,
            eager: true,
            wanted: false,
            however_old: true,
            tried: Vec::new(),
            sent_at: Instant::now(),
            hedged: false,
            push: None,
        });
        if self.transmit(core, st, None) {
            self.start_push(core, st);
        }
    }

    /// Something else is on the clipboard here now.
    pub fn clip_changed(&self, core: &Core) {
        let mut st = lock(&self.state);
        self.offer_clip(core, &mut st, None, false);
        // Frees the memory of a transfer that has been overtaken, and says so.
        let ours = lock(&core.sync).current.as_ref().map(|c| c.rank());
        if let Some((by, i)) = st.incoming.take_if(|(_, i)| Some(i.meta.rank()) < ours) {
            self.refuse_incoming(core, &st, by, &i, Refusal::Older);
        }
    }

    /// Sends the outgoing clip on a connection it has not been on yet.
    pub(super) fn transmit(
        &self,
        core: &Core,
        st: &mut State,
        on: Option<&Arc<Connection>>,
    ) -> bool {
        let Some(o) = &mut st.outgoing else {
            return false;
        };
        let t = &core.timings;
        let Some(conn) = on
            .cloned()
            .or_else(|| best(&st.connections, &o.tried, t.hedge))
        else {
            return false;
        };
        // The ping goes first. A slow link needs a while for the clip, but
        // answers the ping at once if anybody is there.
        ping(core, &conn, t.send_timeout);
        conn.send([core.clip_frame(&o.clip)]);
        let now = Instant::now();
        if o.tried.is_empty() {
            let meta = &o.clip.meta;
            st.delivery = Some((
                meta.rank(),
                Delivery::Sending {
                    sent: 0,
                    total: meta.size(),
                },
            ));
            core.trace(meta.id, Stage::Sent, Some(self.id));
            o.sent_at = now;
        }
        if !o.tried.contains(&conn.id) {
            o.tried.push(conn.id);
        }
        // Wake the supervisor only if it would otherwise sleep too long, or has
        // to open the connection for large clips.
        if o.needs_push() || now + t.hedge < st.next_look {
            self.wake.notify_one();
        }
        true
    }

    pub(super) fn start_push(&self, core: &Core, st: &mut State) {
        let Some(o) = &mut st.outgoing else { return };
        if !o.needs_push() || o.push.as_ref().is_some_and(|p| p.conn.is_open()) {
            return;
        }
        let Some(conn) = st.connections.iter().rev().find(|c| c.bulk && c.is_open()) else {
            return;
        };
        let push = Arc::new(Push {
            conn: conn.clone(),
            cancelled: AtomicBool::new(false),
            marks: Mutex::new(Marks {
                unanswered: VecDeque::new(),
                since: Instant::now(),
            }),
            written: AtomicBool::new(false),
        });
        o.push = Some(push.clone());
        let clip = o.clip.clone();
        let first = [
            conn.ping(core.time_and_clip(false).0, None, core.timings.send_timeout)
                .1,
            core.clip_frame(&clip),
        ];
        core.spawn(push_clip(
            push,
            first,
            clip.data.clone(),
            core.timings.stall,
        ));
    }

    pub(super) fn on_ack(&self, core: &Core, conn: &Connection, a: &wire::Ack) {
        let Some(mut st) = self.state_if_current(conn) else {
            return;
        };
        let stamp = clip::Stamp {
            ms: a.stamp_ms,
            counter: a.stamp_counter,
        };
        // An answer to an earlier stamp says nothing about a later one that is on
        // its way. The device may have held something else since.
        let this = |r: &Rank| r.0 == stamp && r.1.0 == a.id[..];
        let Some((rank, d)) = st.delivery.filter(|(r, _)| this(r)) else {
            return;
        };
        match AckKind::try_from(a.kind) {
            Ok(AckKind::Received) if is_pending(d) => st.settle(rank, Delivery::Received),
            Ok(AckKind::Applied) if d != Delivery::OnClipboard => {
                st.settle(rank, Delivery::OnClipboard);
                core.trace(rank.1, Stage::Confirmed, Some(self.id));
            }
            Ok(AckKind::Refused) if d != Delivery::OnClipboard => {
                let reason = match Refusal::try_from(a.refusal) {
                    Ok(Refusal::Older) => RefusedBecause::Newer,
                    Ok(Refusal::Paused) => RefusedBecause::Paused,
                    Ok(Refusal::TooLarge) => RefusedBecause::TooLarge,
                    Ok(Refusal::Stale) => RefusedBecause::TooOld,
                    _ => RefusedBecause::Failed,
                };
                st.settle(rank, Delivery::Refused { reason });
            }
            _ => return,
        }
        core.dirty.notify_one();
    }

    pub(super) fn on_push_progress(&self, conn: &Connection, nonce: u64) {
        let mut guard = lock(&self.state);
        let st = &mut *guard;
        let Some(p) = st.outgoing.as_ref().and_then(|o| o.push.as_ref()) else {
            return;
        };
        let Some((_, Delivery::Sending { sent, .. })) = &mut st.delivery else {
            return;
        };
        if p.conn.id != conn.id {
            return;
        }
        let mut marks = lock(&p.marks);
        while let Some((_, at)) = marks.unanswered.pop_front_if(|(n, _)| *n <= nonce) {
            *sent = at;
            marks.since = Instant::now();
        }
    }

    /// Sharing here has been switched off.
    pub fn pause(&self, core: &Core) {
        let mut st = lock(&self.state);
        self.offer_clip(core, &mut st, None, false);
        if let Some((by, i)) = st.incoming.take() {
            self.refuse_incoming(core, &st, by, &i, Refusal::Paused);
        }
    }

    /// Sharing here has been switched back on, or we have found out what is on
    /// our clipboard. A new greeting says so, and the other side can compare.
    pub fn greet_again(&self, core: &Core) {
        let mut st = lock(&self.state);
        if let Some(c) = best(&st.connections, &[], core.timings.hedge) {
            c.send_msg(Msg::Hello(core.hello(false, c.class == PathClass::Vpn)));
        }
        self.offer_clip(core, &mut st, None, true);
    }

    pub fn ask_for_last(&self, core: &Core) {
        self.ask(core, &lock(&self.state), Vec::new());
    }

    fn ask(&self, core: &Core, st: &State, id: Vec<u8>) {
        if let Some(c) = best(&st.connections, &[], core.timings.hedge) {
            c.send_msg(Msg::Want(wire::Want { id }));
        }
    }
}

async fn push_clip(push: Arc<Push>, first: [Bytes; 2], data: ClipData, stall: Duration) {
    let conn = &push.conn;
    let mut rest = clip::join(&data);
    conn.send(first);
    let mut at = 0;
    while !rest.is_empty() && conn.wait_for_room().await {
        if push.cancelled.load(Relaxed) {
            return;
        }
        let part = rest.split_to(rest.len().min(wire::CHUNK));
        let [head, body] = connection::chunk(at, part);
        at += body.len() as u64;
        // An answer after each part shows real progress, and tells a slow
        // connection from a stuck one.
        let (nonce, ping) = conn.ping(0, None, stall);
        {
            let mut marks = lock(&push.marks);
            if marks.unanswered.is_empty() {
                marks.since = Instant::now();
            }
            marks.unanswered.push_back((nonce, at));
        }
        conn.send([head, body, ping]);
    }
    push.written.store(true, Relaxed);
}
