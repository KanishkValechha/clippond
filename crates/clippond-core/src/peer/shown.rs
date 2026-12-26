//! What the user sees of a device.

use super::{
    Peer,
    dialling::Trouble,
    state::{BULK, State, TheirClip, best},
};
use crate::{
    api::{self, Delivery, Device, DeviceState, Event, Unreachable},
    clip::STALE_MS,
    connection::Connection,
    engine::Core,
    lock,
    members::Member,
    wire::Leaving,
};
use clippond_clipboard::ClipId;
use tokio::time::Instant;

impl Peer {
    fn state_of(st: &State, core: &Core) -> DeviceState {
        let t = &core.timings;
        let now = Instant::now();
        let mut control = st.connections.iter().filter(|c| !c.bulk).peekable();
        if control.peek().is_some() {
            let answering = control.any(|c| c.silent_for(now).is_none_or(|late| late < t.overdue));
            return if answering {
                DeviceState::Connected
            } else {
                DeviceState::Checking
            };
        }
        match st.said_goodbye {
            Some(Leaving::Sleeping) => return DeviceState::Asleep,
            Some(Leaving::Quitting) => return DeviceState::NotReachable,
            _ => {}
        }
        let refused = st.is_untrusted() || st.slots.iter().any(|s| s.trouble == Trouble::Version);
        if !refused && now < st.disconnected_since + t.reconnecting {
            DeviceState::Reconnecting
        } else {
            DeviceState::NotReachable
        }
    }

    pub(super) fn show(&self, core: &Core, st: &mut State) {
        let now = Self::state_of(st, core);
        if now != st.shown {
            st.shown = now;
            core.emit(Event::DeviceState {
                device: self.id,
                state: now,
                at_ns: crate::clock::trace_ns(),
            });
        }
        core.dirty.notify_one();
    }

    pub fn device(&self, core: &Core, m: &Member) -> Device {
        let mut guard = lock(&self.state);
        let st = &mut *guard;
        let name = &m.shown();
        let conn = best(&st.connections, &[], core.timings.hedge);
        st.show_numbers(conn.as_deref());
        let why = (st.shown == DeviceState::NotReachable).then(|| {
            if st.is_untrusted() {
                Unreachable::NotTrusted
            } else if st.said_goodbye == Some(Leaving::Quitting) {
                Unreachable::Closed
            } else if core.addrs_of(&self.id).is_empty() {
                Unreachable::NotFound
            } else {
                // Refused only once so far, which is no reason to say so.
                let sure = st.slots[..BULK].iter().map(|s| s.trouble);
                let worst = sure.filter(|t| *t != Trouble::NotTrusted).max();
                worst.unwrap_or(Trouble::None).shown()
            }
        });
        let now = core.clock.boot_ms();
        let ours = lock(&core.sync).current.as_ref().map(|c| c.rank());
        let has_older = |t: &TheirClip| {
            !t.told.private && Some(t.told.rank()) > ours && t.age_ms(now) > STALE_MS
        };
        Device {
            id: self.id,
            name: name.clone(),
            platform: m.platform.clone(),
            state: st.shown,
            reason: api::reason(st.shown, why, name),
            why,
            path: conn.as_ref().map(|c| c.class),
            rtt_us: st.shown_rtt.map(|(_, us)| us),
            last_contact_ms: st.shown_contact,
            paused: st.paused,
            has_older_clip: st.their_clip.as_ref().is_some_and(has_older),
            introduced_by: m.introduced_by,
            introduced: Vec::new(),
        }
    }

    pub fn delivery(&self, id: &ClipId) -> Option<Delivery> {
        lock(&self.state)
            .delivery
            .filter(|(r, _)| r.1 == *id)
            .map(|(_, d)| d)
    }
}

impl State {
    /// Numbers that change with every message would have every open window drawn
    /// again for nothing. So the round trip is shown anew only when it differs
    /// by a lot, and the last contact only once it matters.
    fn show_numbers(&mut self, conn: Option<&Connection>) {
        let rtt = conn.and_then(|c| Some((c.id, c.rtt_us()?)));
        let same = matches!((rtt, self.shown_rtt), (Some((id, new)), Some((old_id, old)))
            if id == old_id && new.abs_diff(old) <= (old / 2).max(2000));
        if !same {
            self.shown_rtt = rtt;
        }
        if self.shown != DeviceState::Connected || self.shown_contact.is_none() {
            let heard = self.connections.iter().map(|c| c.heard.wall_ms()).max();
            self.shown_contact = heard.max(self.last_contact_ms);
        }
    }
}
