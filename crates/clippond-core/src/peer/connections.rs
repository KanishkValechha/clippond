//! The connections to a device, from the greeting to the last goodbye.

use super::{
    Peer, is_looking, ping,
    sending::OutgoingClip,
    state::{BULK, State, slot_of},
};
use crate::{
    connection::{Connection, FrameReader, Greeted},
    engine::Core,
    lock,
    net::PathClass,
    wire::{self, Leaving, Msg},
};
use std::sync::{Arc, atomic::Ordering::Release};

/// How many connections of one kind may be open. Two while one replaces another.
const MAX_ALIKE: usize = 2;

impl Peer {
    fn may_connect(&self, core: &Core, st: &State, session: u64) -> bool {
        // Or it quit while this connection was being made.
        let quit = st.said_goodbye == Some(Leaving::Quitting) && st.session == Some(session);
        !self.gone.is_set() && !core.is_asleep() && !quit
    }

    /// Takes on a connection whose other side has greeted us. `own` is the
    /// attempt that made it, if we did.
    pub fn add_connection(
        self: &Arc<Self>,
        core: &Arc<Core>,
        g: Greeted,
        bulk: bool,
        own: Option<u64>,
    ) {
        if core.suspensions() != g.suspensions {
            return;
        }
        let h = &g.theirs;
        let session = h.session;
        // Asked twice, as nothing that follows may happen with this lock held,
        // nor on the word of somebody who has been removed.
        if !self.may_connect(core, &lock(&self.state), session) {
            return;
        }
        core.learn_time(h.clock_ms);
        // The greetings on control connections say the same, and news follows on
        // those. This one may be older.
        let mut their_clip = None;
        if !bulk {
            core.learn(
                &self.id,
                &h.name,
                &h.addrs,
                Some((&h.platform, &h.discovery_id)),
            );
            their_clip = h.clip.as_ref().and_then(|c| core.learn_clip_state(c));
        }
        let version = wire::clean_version(&h.version);
        let (paused, looking, we_greeted) = (h.paused, is_looking(h), g.we_greeted);
        let (conn, frames) = Connection::new(core.next_number(), bulk, g);
        core.callers.device_seen(self.id, conn.remote_ip);

        let mut guard = lock(&self.state);
        let st = &mut *guard;
        if !self.may_connect(core, st, session) {
            return;
        }
        if st.session != Some(session) {
            st.forget_last_run(core);
            st.session = Some(session);
        }
        self.close_duplicates(core, st, &conn);
        st.connections.push(conn.clone());
        st.said_goodbye = None;
        if !bulk {
            st.version = version;
            st.set_taking_part(paused, looking);
        }
        let slot = if bulk { BULK } else { slot_of(conn.class) };
        st.forgive_failures(slot);
        st.stop_dials_for(slot, own);

        if !we_greeted {
            conn.send_msg(Msg::Hello(core.hello(bulk, conn.class == PathClass::Vpn)));
        }
        ping(core, &conn, core.timings.ping_timeout);
        if bulk {
            self.start_push(core, st);
        } else {
            conn.send_msg(Msg::Members(core.members_wire()));
            self.set_their_clip(core, st, their_clip, true, Some(&conn));
            // Dialled because the last one went quiet with a clip on it.
            let waits = |o: &OutgoingClip| o.hedged && !o.tried.contains(&conn.id);
            if st.outgoing.as_ref().is_some_and(waits) {
                self.transmit(core, st, Some(&conn));
            }
        }
        self.show(core, st);
        drop(guard);
        core.spawn(self.clone().run(core.clone(), conn, frames));
        self.wake.notify_one();
    }

    /// Makes room for `new`. Both sides may have dialled at once. One of them has
    /// to choose, or each could close the connection the other kept. The other
    /// waits to be told, but not for ever.
    fn close_duplicates(&self, core: &Core, st: &mut State, new: &Connection) {
        let keep = if core.me < self.id { 0 } else { MAX_ALIKE - 1 };
        let same = |c: &&Arc<Connection>| c.bulk == new.bulk && (new.bulk || c.class == new.class);
        let alike: Vec<_> = st.connections.iter().filter(same).cloned().collect();
        // The oldest come first.
        for c in &alike[..alike.len().saturating_sub(keep)] {
            st.connections.retain(|o| o.id != c.id);
            st.note_contact(c);
            st.incoming.take_if(|(by, _)| *by == c.id);
            c.finish(Leaving::Duplicate);
        }
    }

    /// One task per connection. It reads, and writes what senders could not.
    async fn run(self: Arc<Self>, core: Arc<Core>, conn: Arc<Connection>, mut frames: FrameReader) {
        struct End(Arc<Peer>, Arc<Core>, Arc<Connection>);
        impl Drop for End {
            fn drop(&mut self) {
                let Self(peer, core, conn) = self;
                peer.remove_connection(core, &mut lock(&peer.state), conn);
                conn.ended.set();
                peer.wake.notify_one();
            }
        }
        let _end = End(self.clone(), core.clone(), conn.clone());
        let read = async {
            // Any error ends this connection and nothing else.
            while let Ok(frame) = frames.next().await {
                if core.suspensions() != conn.suspensions {
                    return;
                }
                let Ok(msg) = wire::decode(frame) else { return };
                // A message this version does not know.
                let Some(msg) = msg else { continue };
                match self.handle(&core, &conn, msg) {
                    Ok(None) => {}
                    Ok(Some(done)) => {
                        self.check_content(&core, done).await;
                        conn.is_checking.store(false, Release);
                    }
                    Err(HangUp) => return,
                }
            }
        };
        tokio::select! {
            biased;
            () = conn.write_loop(core.timings.linger) => {}
            () = read => {}
        }
    }

    /// Forgets a connection that has ended or stopped answering.
    pub(super) fn remove_connection(&self, core: &Core, st: &mut State, conn: &Arc<Connection>) {
        conn.close();
        let Some(at) = st.connections.iter().position(|c| c.id == conn.id) else {
            return;
        };
        st.connections.remove(at);
        st.note_contact(conn);
        let connected = st.connected();
        let own = if conn.bulk { BULK } else { slot_of(conn.class) };
        st.retry_after_loss(conn.since, core, |slot| slot == own || !connected);
        st.incoming.take_if(|(by, _)| *by == conn.id);
        if !connected {
            if !conn.bulk {
                st.now_disconnected();
            }
        } else if let Some(o) = &mut st.outgoing {
            if o.push.as_ref().is_some_and(|p| p.conn.id == conn.id) {
                o.cancel_push();
            }
            if o.tried.contains(&conn.id) {
                self.transmit(core, st, None);
            }
        }
        self.show(core, st);
    }

    /// We were asleep, or stopped, so none of them can be relied on.
    pub fn drop_connections(&self) {
        let mut st = lock(&self.state);
        st.drop_connections();
        st.short_lived = 0;
    }

    /// Lets go of everything without a word, to make room for a new pairing.
    pub fn retire(&self) {
        let mut st = lock(&self.state);
        self.gone.set();
        st.drop_connections();
        st.stop_dialling();
    }

    /// Says a last thing on every connection and lets go of them.
    pub fn say_goodbye(
        &self,
        core: &Core,
        why: Leaving,
        first: Option<Msg>,
    ) -> Vec<Arc<Connection>> {
        let mut st = lock(&self.state);
        if why == Leaving::Removed {
            self.gone.set();
        }
        let connections = std::mem::take(&mut st.connections);
        for c in &connections {
            st.note_contact(c);
            // On each of them, as the first goodbye it reads ends them all.
            if let Some(m) = &first {
                c.send_msg(m.clone());
            }
            c.finish(why);
        }
        st.stop_dialling();
        st.drop_connections();
        self.show(core, &mut st);
        connections
    }
}

/// The peer broke the protocol or is leaving. Either way this connection ends.
pub(super) struct HangUp;
