//! What to do with each message that comes in.

use super::{
    Peer, connections::HangUp, is_looking, receiving::IncomingClip, state::State, with_jitter,
};
use crate::{
    connection::Connection,
    engine::Core,
    lock,
    wire::{self, Leaving, Msg},
};
use std::sync::{Arc, MutexGuard, atomic::Ordering::Release};
use tokio::time::Instant;

impl Peer {
    /// What we know about the device, for as long as this connection has a say in
    /// it. It has none once it was given up, or once the device was removed or
    /// has restarted. One that we chose to close may still bring news, because
    /// the other side doesn't know that yet.
    pub(super) fn state_if_current(&self, conn: &Connection) -> Option<MutexGuard<'_, State>> {
        let st = lock(&self.state);
        let ours = conn.is_finishing() || st.connections.iter().any(|c| c.id == conn.id);
        (ours && !self.gone.is_set() && st.session == Some(conn.session)).then_some(st)
    }

    pub(super) fn handle(
        self: &Arc<Self>,
        core: &Arc<Core>,
        conn: &Arc<Connection>,
        msg: Msg,
    ) -> Result<Option<IncomingClip>, HangUp> {
        if self.state_if_current(conn).is_none() {
            return Err(HangUp);
        }
        match msg {
            Msg::Ping(p) => self.on_ping(core, conn, &p),
            Msg::Pong(p) => self.on_pong(core, conn, &p),
            Msg::Clip(c) => return Ok(self.on_clip(core, conn, c)),
            Msg::Chunk(c) => return self.on_chunk(conn, &c),
            Msg::Ack(a) => self.on_ack(core, conn, &a),
            Msg::Want(w) if w.id.is_empty() => core.copy_ours_again(),
            Msg::Want(w) => self.on_want(core, conn, &w)?,
            Msg::Members(m) => core.merge_members(self, &m),
            Msg::Status(s) => {
                core.learn(&self.id, &s.name, &s.addrs, None);
                self.on_status(core, conn, s.paused);
            }
            Msg::Hello(h) => self.on_hello(core, conn, &h)?,
            Msg::Goodbye(g) => {
                let why = Leaving::try_from(g.reason).unwrap_or(Leaving::Unknown);
                self.on_goodbye(core, conn, why);
                return Err(HangUp);
            }
        }
        Ok(None)
    }

    fn on_ping(&self, core: &Core, conn: &Connection, p: &wire::Ping) {
        core.learn_time(p.clock_ms);
        self.on_clip_state(core, conn, p.clip.as_ref());
        let (clock_ms, clip) = core.time_and_clip(!conn.bulk);
        conn.send_msg(Msg::Pong(wire::Ping {
            nonce: p.nonce,
            clock_ms,
            clip,
        }));
    }

    fn on_pong(&self, core: &Core, conn: &Connection, p: &wire::Ping) {
        core.learn_time(p.clock_ms);
        let real = conn.pong(p.nonce);
        self.on_clip_state(core, conn, p.clip.as_ref());
        if conn.bulk && real {
            self.on_push_progress(conn, p.nonce);
        }
        core.dirty.notify_one();
    }

    /// The next part of a large clip. Returns the clip once it is complete.
    fn on_chunk(&self, conn: &Connection, c: &wire::Chunk) -> Result<Option<IncomingClip>, HangUp> {
        let mut st = self.state_if_current(conn).ok_or(HangUp)?;
        // It was refused or overtaken while the rest was on its way.
        let Some((_, i)) = st.incoming.as_mut().filter(|(by, _)| *by == conn.id) else {
            return Ok(None);
        };
        let end = i.got.len() as u64 + c.data.len() as u64;
        if c.offset != i.got.len() as u64 || c.data.is_empty() || end > i.meta.size() {
            return Err(HangUp);
        }
        i.got.extend_from_slice(&c.data);
        i.at = Instant::now();
        if end < i.meta.size() {
            return Ok(None);
        }
        conn.is_checking.store(true, Release);
        Ok(st.incoming.take().map(|(_, i)| i))
    }

    fn on_want(&self, core: &Core, conn: &Connection, w: &wire::Want) -> Result<(), HangUp> {
        let mut st = self.state_if_current(conn).ok_or(HangUp)?;
        if let Some(o) = st
            .outgoing
            .as_mut()
            .filter(|o| o.clip.meta.id.0 == w.id[..])
        {
            o.wanted = true;
            self.start_push(core, &mut st);
            self.wake.notify_one();
        } else {
            self.send_old_clip(core, &mut st, &w.id);
            self.wake.notify_one();
        }
        Ok(())
    }

    /// It greets again when it resumes, or once it knows what is on its clipboard.
    fn on_hello(&self, core: &Core, conn: &Connection, h: &wire::Hello) -> Result<(), HangUp> {
        core.learn_time(h.clock_ms);
        let their_clip = h.clip.as_ref().and_then(|c| core.learn_clip_state(c));
        let mut st = self.state_if_current(conn).ok_or(HangUp)?;
        if conn.session != h.session {
            return Err(HangUp);
        }
        st.set_taking_part(h.paused, is_looking(h));
        self.set_their_clip(core, &mut st, their_clip, true, None);
        core.dirty.notify_one();
        Ok(())
    }

    fn on_goodbye(&self, core: &Core, conn: &Arc<Connection>, why: Leaving) {
        let mut st = lock(&self.state);
        if why == Leaving::Duplicate {
            if let Some(at) = st.connections.iter().position(|c| c.id == conn.id) {
                st.connections.remove(at);
                st.note_contact(conn);
                // It chose another connection, so ours is not lost. Anything
                // unanswered goes again there, and repeats are harmless.
                if st
                    .outgoing
                    .as_ref()
                    .is_some_and(|o| o.tried.contains(&conn.id))
                {
                    self.transmit(core, &mut st, None);
                }
                st.incoming.take_if(|(by, _)| *by == conn.id);
                if !st.connected() {
                    st.now_disconnected();
                }
            }
            return;
        }
        if !st.connections.iter().any(|c| c.id == conn.id) {
            return;
        }
        st.drop_connections();
        st.said_goodbye = Some(why);
        // It is leaving on purpose, so there is no hurry to try again.
        let last = Instant::now() + with_jitter(core.timings.retry_after(u32::MAX));
        for s in &mut st.slots {
            s.failures = core.timings.retry.len() as u32;
            s.next = last;
        }
        self.show(core, &mut st);
    }

    /// What it says it holds, if it says so.
    fn on_clip_state(&self, core: &Core, conn: &Connection, clip: Option<&wire::ClipState>) {
        let Some(c) = clip else { return };
        let their_clip = core.learn_clip_state(c);
        let mut st = lock(&self.state);
        if !st.connections.iter().any(|c| c.id == conn.id) {
            return;
        }
        // If that changed while we were connecting, its greeting was wrong.
        if (st.paused, st.looking) != (c.paused, c.looking) {
            st.set_taking_part(c.paused, c.looking);
            core.dirty.notify_one();
        }
        self.set_their_clip(core, &mut st, their_clip, false, None);
    }

    fn on_status(&self, core: &Core, conn: &Connection, paused: bool) {
        let Some(mut st) = self.state_if_current(conn) else {
            return;
        };
        let looking = st.looking;
        st.set_taking_part(paused, looking);
        self.offer_clip(core, &mut st, None, true);
        core.dirty.notify_one();
    }
}
