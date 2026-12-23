//! Looks at the whole device each time it wakes, and does what is due.

use super::{
    Peer, ping,
    sending::OutgoingClip,
    state::{BULK, ExtraDial, State, best, slot_of},
};
use crate::{
    api::Delivery,
    connection::Connection,
    engine::Core,
    lock,
    net::{PathAddr, PathClass},
};
use std::{sync::Arc, time::Duration};
use tokio::time::Instant;

/// Anybody can make discovery say anything, so what it says gets few dials and
/// takes nothing away from the others.
const EXTRA_DIAL_EVERY: Duration = Duration::from_secs(1);

/// Attempts of one sort under way at a time: those that discovery caused, and
/// those of each slot.
const AT_ONCE: usize = 3;

/// When the supervisor has to look again: as soon as the first thing falls due.
struct NextLook {
    now: Instant,
    at: Instant,
}

impl NextLook {
    fn by(&mut self, due: Instant) {
        if due > self.now {
            self.at = self.at.min(due);
        }
    }
}

/// Where the device may be.
struct Addresses {
    all: Vec<PathAddr>,
    /// Those that discovery names now.
    found: Vec<PathAddr>,
}

impl Addresses {
    fn of(&self, class: PathClass) -> Vec<PathAddr> {
        let of_class = self.all.iter().filter(|a| a.class == class);
        of_class.copied().collect()
    }
}

impl Peer {
    /// Keeps the device looked after until it is removed.
    pub async fn supervise(self: Arc<Self>, core: Arc<Core>) {
        loop {
            let (me, c) = (self.clone(), core.clone());
            let run = tokio::spawn(async move {
                loop {
                    let next = me.do_what_is_due(&c);
                    tokio::select! {
                        () = me.wake.notified() => {}
                        () = tokio::time::sleep_until(next) => {}
                        () = me.gone.wait() => return,
                        () = c.stop.wait() => return,
                    }
                }
            });
            if run.await.is_ok() {
                return;
            }
            // It panicked. What it knew is still in `state`, so start another.
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// Returns when to look again.
    fn do_what_is_due(self: &Arc<Self>, core: &Arc<Core>) -> Instant {
        let now = Instant::now();
        let mut next = NextLook {
            now,
            at: now + Duration::from_secs(60),
        };
        let mut guard = lock(&self.state);
        let st = &mut *guard;
        if !self.gone.is_set() && !core.is_asleep() {
            self.check_connections(core, st, &mut next);
            self.dial_what_is_missing(core, st, &mut next);
            self.offer_clip(core, st, None, false);
            self.start_push(core, st);
            self.hurry_small_clip(core, st, &mut next);
            if !st.connected() {
                next.by(st.disconnected_since + core.timings.reconnecting);
            }
            self.show(core, st);
        }
        st.next_look = next.at;
        next.at
    }

    /// Gives up the connections that have stopped answering.
    fn check_connections(&self, core: &Core, st: &mut State, next: &mut NextLook) {
        let push = st.outgoing.as_ref().and_then(|o| o.push.as_ref());
        let push = push.and_then(|p| Some((p.conn.id, p.waiting_since()?)));
        let mut dead = Vec::new();
        for c in &st.connections {
            let push_waits = push.filter(|(on, _)| *on == c.id).map(|(_, since)| since);
            if !self.is_alive(core, c, push_waits, next) {
                dead.push(c.clone());
            }
        }
        for d in dead {
            // A route that stopped carrying one connection carries none.
            let same_route =
                |c: &&Arc<Connection>| c.id == d.id || (c.bulk && !d.bulk && c.class == d.class);
            let lost: Vec<_> = st.connections.iter().filter(same_route).cloned().collect();
            for c in lost {
                self.remove_connection(core, st, &c);
            }
        }
    }

    /// Whether a connection still answers in time. If it has been quiet, asks.
    /// `push_waits` says since when a large clip on it makes no progress.
    fn is_alive(
        &self,
        core: &Core,
        conn: &Connection,
        push_waits: Option<Instant>,
        next: &mut NextLook,
    ) -> bool {
        let (now, t) = (next.now, &core.timings);
        // Here it is not enough that the other side says something.
        if let Some(since) = push_waits {
            if now >= since + t.stall {
                return false;
            }
            next.by(since + t.stall);
        }
        if let Some((since, limit)) = conn.unanswered_since() {
            if now >= since + limit {
                return false;
            }
            if now >= since + t.overdue {
                conn.wake_when_heard();
            }
            next.by(since + t.hedge);
            next.by(since + t.overdue);
            next.by(since + limit);
            return true;
        }
        let due = conn.heard.at() + core.ping_every();
        if now >= due {
            core.callers.device_seen(self.id, conn.remote_ip);
            ping(core, conn, t.ping_timeout);
            next.by(now + t.overdue);
        } else {
            next.by(due);
        }
        true
    }

    fn dial_what_is_missing(
        self: &Arc<Self>,
        core: &Arc<Core>,
        st: &mut State,
        next: &mut NextLook,
    ) {
        let eager = st.eager_interval(core);
        let addrs = Addresses {
            all: core.addrs_of(&self.id),
            found: core.found_of(&self.id),
        };
        st.tried_found.retain(|a| addrs.found.contains(a));
        for class in [PathClass::Lan, PathClass::Vpn] {
            let have = st.connections.iter().any(|c| !c.bulk && c.class == class);
            if !have || st.slots[slot_of(class)].redial {
                self.dial_route(core, st, class, &addrs, eager, next);
            }
        }
        self.dial_for_large_clips(core, st, &addrs, next);
    }

    /// Dials the addresses of one kind of route when it is time to. `eager` is
    /// how often to start a fresh attempt beside one that has no answer yet.
    fn dial_route(
        self: &Arc<Self>,
        core: &Arc<Core>,
        st: &mut State,
        class: PathClass,
        addrs: &Addresses,
        eager: Option<Duration>,
        next: &mut NextLook,
    ) {
        let (now, slot) = (next.now, slot_of(class));
        let s = &mut st.slots[slot];
        // When there is no room, the end of one wakes us.
        if let Some(every) = eager
            && s.trouble.is_absence()
            && s.late.len() + 1 < AT_ONCE
            && let Some(started) = s.dial.as_ref().map(|d| d.started)
        {
            if now >= started + every {
                s.late.extend(s.dial.take());
            } else {
                next.by(started + every);
            }
        }
        if s.dial.is_none() {
            let to = addrs.of(class);
            if to.is_empty() {
                return;
            }
            if now >= s.next {
                st.tried_found.extend(&to);
                self.start_dial(core, st, slot, to);
                if let Some(every) = eager {
                    next.by(now + every);
                }
                return;
            }
            next.by(s.next);
        }
        self.dial_newly_found(core, st, class, &addrs.found, next);
    }

    /// Tries an address that discovery has just come up with at once, beside
    /// whatever the slot is doing.
    fn dial_newly_found(
        self: &Arc<Self>,
        core: &Arc<Core>,
        st: &mut State,
        class: PathClass,
        found: &[PathAddr],
        next: &mut NextLook,
    ) {
        let untried = |a: &&PathAddr| a.class == class && !st.tried_found.contains(a);
        let new: Vec<_> = found.iter().filter(untried).copied().collect();
        // When there is no room, the end of an extra dial wakes us.
        if new.is_empty() || st.extra_dials.len() >= AT_ONCE {
            return;
        }
        if next.now < st.next_extra_dial {
            return next.by(st.next_extra_dial);
        }
        st.next_extra_dial = next.now + EXTRA_DIAL_EVERY;
        next.by(st.next_extra_dial);
        st.tried_found.extend(&new);
        let slot = slot_of(class);
        let dial = self.dial(core, slot, new);
        st.extra_dials.push(ExtraDial { slot, dial });
    }

    /// Opens the connection for large clips beside the best one there is.
    fn dial_for_large_clips(
        self: &Arc<Self>,
        core: &Arc<Core>,
        st: &mut State,
        addrs: &Addresses,
        next: &mut NextLook,
    ) {
        if st.slots[BULK].dial.is_some() || st.connections.iter().any(|c| c.bulk) {
            return;
        }
        let Some(best) = best(&st.connections, &[], core.timings.hedge) else {
            return;
        };
        // Whoever dialled opens it, unless there is something to send now.
        let to = match best.dialled {
            Some(addr) => vec![PathAddr {
                class: best.class,
                addr,
            }],
            None if st.outgoing.as_ref().is_some_and(OutgoingClip::needs_push) => {
                addrs.of(best.class)
            }
            None => return,
        };
        if to.is_empty() {
            return;
        }
        if next.now >= st.slots[BULK].next {
            self.start_dial(core, st, BULK, to);
        } else {
            next.by(st.slots[BULK].next);
        }
    }

    /// Sends a small clip that has no answer yet on a second connection, and
    /// after a while tells the user that it takes longer.
    fn hurry_small_clip(&self, core: &Core, st: &mut State, next: &mut NextLook) {
        let (now, t) = (next.now, &core.timings);
        let Some(o) = st.outgoing.as_mut().filter(|o| o.clip.meta.is_small()) else {
            return;
        };
        if now >= o.sent_at + t.send_timeout {
            st.delivery = Some((o.clip.meta.rank(), Delivery::Retrying));
        }
        next.by(o.sent_at + t.send_timeout);
        next.by(o.sent_at + t.hedge);
        if o.hedged || now < o.sent_at + t.hedge {
            return;
        }
        o.hedged = true;
        if !self.transmit(core, st, None) {
            // No spare to try it on, so look for another way there.
            for s in &mut st.slots[..BULK] {
                s.redial = true;
                s.next = now;
            }
            self.wake.notify_one();
        }
    }
}
