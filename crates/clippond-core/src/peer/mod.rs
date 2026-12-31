//! One paired device: its connections, the timers that keep them honest, and
//! the clip on its way there.
//!
//! Everything about a device sits behind one lock. The supervisor looks at the
//! whole of it each time it wakes, does what is due and sleeps until the next
//! thing. Nothing depends on having seen a particular event.

mod connections;
mod dialling;
mod messages;
mod receiving;
mod sending;
mod shown;
mod state;
mod supervisor;

use crate::{
    api::DeviceState,
    connection::{Connection, LastHeard},
    engine::Core,
    identity::DeviceId,
    latch::Latch,
    lock,
    wire::{self, Msg},
};
pub(crate) use receiving::Receipt;

use dialling::Trouble;
use state::{DialSlot, State, best};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::Notify, time::Instant};

pub(crate) struct Peer {
    pub id: DeviceId,
    tls: Arc<rustls::ClientConfig>,
    wake: Arc<Notify>,
    pub gone: Latch,
    state: Mutex<State>,
}

impl Peer {
    pub fn new(core: &Core, id: DeviceId) -> Arc<Self> {
        let now = Instant::now();
        let slot = || DialSlot {
            failures: 0,
            next: now,
            dial: None,
            late: Vec::new(),
            redial: false,
            trouble: Trouble::None,
            refusals: 0,
        };
        Arc::new(Self {
            id,
            tls: core.tls.client_sync(id),
            wake: Arc::default(),
            gone: Latch::new(),
            state: Mutex::new(State {
                connections: Vec::new(),
                session: None,
                version: None,
                slots: [slot(), slot(), slot()],
                extra_dials: Vec::new(),
                next_extra_dial: now,
                tried_found: Vec::new(),
                paused: false,
                looking: false,
                their_clip: None,
                said_goodbye: None,
                short_lived: 0,
                disconnected_since: now,
                last_contact_ms: None,
                outgoing: None,
                delivery: None,
                incoming: None,
                shown: DeviceState::Reconnecting,
                shown_rtt: None,
                shown_contact: None,
                next_look: now,
            }),
        })
    }

    pub fn heard(&self, core: &Core) -> Arc<LastHeard> {
        LastHeard::new(core.clock.clone(), self.wake.clone())
    }

    pub fn send_to_best(&self, core: &Core, m: Msg) {
        let st = lock(&self.state);
        if let Some(c) = best(&st.connections, &[], core.timings.hedge) {
            c.send_msg(m);
        }
    }

    pub fn is_connected(&self) -> bool {
        lock(&self.state).connected()
    }
}

/// Proof of life for a connection, wrapped around what we hold.
fn ping(core: &Core, conn: &Connection, limit: Duration) {
    let (clock_ms, clip) = core.time_and_clip(!conn.bulk);
    conn.send([conn.ping(clock_ms, clip, limit).1]);
}

/// Up to 20% sooner, so that devices which lost each other together don't stay
/// in step.
fn with_jitter(d: Duration) -> Duration {
    d.mul_f64(0.8 + 0.2 * f64::from(getrandom::u32().unwrap_or(u32::MAX / 2)) / f64::from(u32::MAX))
}

fn is_looking(h: &wire::Hello) -> bool {
    h.clip.as_ref().is_some_and(|c| c.looking)
}
