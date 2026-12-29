//! What we know about a device, all of it behind one lock.

use super::{dialling::Trouble, receiving::IncomingClip, sending::OutgoingClip, with_jitter};
use crate::{
    api::{Delivery, DeviceState},
    clip::{Rank, STALE_MS, Told},
    connection::Connection,
    engine::Core,
    lock,
    net::{PathAddr, PathClass},
    wire::Leaving,
};
use std::{sync::Arc, time::Duration};
use tokio::{task::AbortHandle, time::Instant};

pub(super) struct State {
    /// Every open connection, newest last.
    pub(super) connections: Vec<Arc<Connection>>,
    pub(super) session: Option<u64>,
    /// Of Clippond there, as it says.
    pub(super) version: Option<String>,
    pub(super) slots: [DialSlot; 3],
    /// Attempts at addresses that discovery has just come up with, beside the
    /// ones in the slots.
    pub(super) extra_dials: Vec<ExtraDial>,
    pub(super) next_extra_dial: Instant,
    /// What discovery says now and we have tried.
    pub(super) tried_found: Vec<PathAddr>,
    pub(super) paused: bool,
    /// It doesn't know yet what is on its clipboard, and will say when it does.
    pub(super) looking: bool,
    /// What it holds, as far as we know.
    pub(super) their_clip: Option<TheirClip>,
    pub(super) said_goodbye: Option<Leaving>,
    /// Connections in a row that broke soon after they were made.
    pub(super) short_lived: u32,
    /// When the last connection went, or when we first started looking.
    pub(super) disconnected_since: Instant,
    pub(super) last_contact_ms: Option<u64>,
    /// The current clip, while it is on its way there. Never any other clip.
    pub(super) outgoing: Option<OutgoingClip>,
    /// How the last clip meant for it is doing. The user still wants to know
    /// when there is nothing left to send.
    pub(super) delivery: Option<(Rank, Delivery)>,
    /// A large clip on its way here, and the connection it comes by. One for
    /// the whole device, however many connections it opens.
    pub(super) incoming: Option<(u64, IncomingClip)>,
    pub(super) shown: DeviceState,
    pub(super) shown_rtt: Option<(u64, u64)>,
    pub(super) shown_contact: Option<u64>,
    /// When the supervisor plans to look again.
    pub(super) next_look: Instant,
}

#[derive(Clone, Copy)]
pub(super) struct TheirClip {
    pub(super) told: Told,
    /// When it said so, by the boot clock.
    pub(super) at: u64,
}

impl TheirClip {
    pub(super) fn age_ms(&self, now: u64) -> u64 {
        self.told.age_ms.saturating_add(now.saturating_sub(self.at))
    }
}

/// What the user is told about a clip that has nowhere to go yet.
pub(super) fn is_pending(d: Delivery) -> bool {
    matches!(
        d,
        Delivery::Waiting | Delivery::Sending { .. } | Delivery::Retrying
    )
}

/// Slots 0 and 1 hold one connection for each kind of route. Slot 2 is for
/// large clips.
pub(super) const BULK: usize = 2;

pub(super) fn slot_of(class: PathClass) -> usize {
    match class {
        PathClass::Lan => 0,
        PathClass::Vpn => 1,
    }
}

pub(super) struct DialSlot {
    pub(super) failures: u32,
    pub(super) next: Instant,
    pub(super) dial: Option<Dial>,
    /// Earlier attempts that have had no answer yet, though it was time for a
    /// fresh one.
    pub(super) late: Vec<Dial>,
    /// Dial even though there is a connection, because it may be dead.
    pub(super) redial: bool,
    pub(super) trouble: Trouble,
    /// Times in a row that it refused our key. Counted for each route, because
    /// both are tried at the same moment.
    pub(super) refusals: u32,
}

impl DialSlot {
    pub(super) fn take_dials(&mut self) -> impl Iterator<Item = Dial> {
        self.late.drain(..).chain(self.dial.take())
    }
    /// Once can happen to a device that was only just paired.
    fn is_untrusted(&self) -> bool {
        self.refusals >= 2
    }
}

pub(super) struct Dial {
    pub(super) number: u64,
    pub(super) started: Instant,
    pub(super) task: AbortHandle,
}

pub(super) struct ExtraDial {
    pub(super) slot: usize,
    pub(super) dial: Dial,
}

impl State {
    pub(super) fn connected(&self) -> bool {
        self.connections.iter().any(|c| !c.bulk)
    }

    pub(super) fn note_contact(&mut self, c: &Connection) {
        self.last_contact_ms = self.last_contact_ms.max(Some(c.heard.wall_ms()));
    }

    /// The first loss is retried at once. A peer that keeps hanging up must not
    /// have us dialling in a tight loop.
    pub(super) fn retry_after_loss(
        &mut self,
        since: Instant,
        core: &Core,
        which: impl Fn(usize) -> bool,
    ) {
        let now = Instant::now();
        let young = now - since < core.timings.settled;
        self.short_lived = if young { self.short_lived + 1 } else { 0 };
        let wait = match self.short_lived {
            0 | 1 => Duration::ZERO,
            n => with_jitter(core.timings.retry_after(n - 1)),
        };
        for (_, s) in self.slots.iter_mut().enumerate().filter(|(i, _)| which(*i)) {
            s.next = now + wait;
        }
    }

    /// How often to start a fresh attempt, if it was here until just now.
    /// Nobody tells us when the way there works again.
    pub(super) fn eager_interval(&self, core: &Core) -> Option<Duration> {
        let lost = !self.connected() && self.said_goodbye.is_none();
        (lost && self.disconnected_since.elapsed() < core.eager_for())
            .then_some(core.timings.eager_every)
    }

    /// It restarted, so everything older leads to a dead process.
    pub(super) fn forget_last_run(&mut self, core: &Core) {
        if let Some(young) = self.connections.iter().map(|c| c.since).max() {
            self.retry_after_loss(young, core, |_| true);
        }
        self.drop_connections();
        self.delivery = None;
    }

    /// There is a new connection in `slot`, so the device can be reached.
    pub(super) fn forgive_failures(&mut self, slot: usize) {
        let now = Instant::now();
        for (i, s) in self.slots.iter_mut().enumerate() {
            s.trouble = Trouble::None;
            s.refusals = 0;
            s.failures = 0;
            // Try the rest at once, unless it has been coming and going.
            if i != slot && self.short_lived <= 1 {
                s.next = now;
            }
        }
    }

    /// Ends the attempts to fill `slot`, except `own`, which has just done so.
    pub(super) fn stop_dials_for(&mut self, slot: usize, own: Option<u64>) {
        let extra = self.extra_dials.extract_if(.., |e| e.slot == slot);
        let all = self.slots[slot].take_dials().chain(extra.map(|e| e.dial));
        for d in all.filter(|d| own != Some(d.number)) {
            d.task.abort();
        }
    }

    pub(super) fn stop_dialling(&mut self) {
        let extra_dials = self.extra_dials.drain(..).map(|t| t.dial);
        for d in extra_dials.chain(self.slots.iter_mut().flat_map(DialSlot::take_dials)) {
            d.task.abort();
        }
    }

    /// It holds something later than we do, but too old to come by itself.
    pub(super) fn has_older_clip(&self, core: &Core, now: u64) -> bool {
        let ours = lock(&core.sync).current.as_ref().map(|c| c.rank());
        self.their_clip.as_ref().is_some_and(|t| {
            !t.told.private && Some(t.told.rank()) > ours && t.age_ms(now) > STALE_MS
        })
    }

    pub(super) fn is_untrusted(&self) -> bool {
        self.slots[..BULK].iter().any(DialSlot::is_untrusted)
    }

    pub(super) fn drop_connections(&mut self) {
        for c in std::mem::take(&mut self.connections) {
            self.note_contact(&c);
            c.close();
        }
        self.now_disconnected();
    }

    /// The last connection has gone. What happens next is decided afresh when
    /// there is another.
    pub(super) fn now_disconnected(&mut self) {
        self.disconnected_since = Instant::now();
        self.their_clip = None;
        self.incoming = None;
        self.stop_sending();
    }

    /// It says whether it takes part. If not, it has stopped sending halfway.
    pub(super) fn set_taking_part(&mut self, paused: bool, looking: bool) {
        (self.paused, self.looking) = (paused, looking);
        if paused || looking {
            self.incoming = None;
        }
    }

    pub(super) fn stop_sending(&mut self) {
        self.outgoing = None;
        if let Some((_, d)) = self.delivery.as_mut().filter(|(_, d)| is_pending(*d)) {
            *d = Delivery::Waiting;
        }
    }

    pub(super) fn settle(&mut self, clip: Rank, d: Delivery) {
        self.outgoing = None;
        self.delivery = Some((clip, d));
    }
}

/// The connection to use now, leaving out `except`. One that is answering
/// comes first, then the quicker one. The LAN wins when it is close, but never
/// by name alone.
pub(super) fn best(
    connections: &[Arc<Connection>],
    except: &[u64],
    hedge: Duration,
) -> Option<Arc<Connection>> {
    let now = Instant::now();
    let quiet = |c: &Arc<Connection>| c.silent_for(now).is_some_and(|d| d > hedge);
    // Two of one kind share a route, so the newer is the safer choice.
    let pick = |class| {
        let mut of = connections
            .iter()
            .rev()
            .filter(|c| !c.bulk && c.class == class && c.is_open() && !except.contains(&c.id));
        let newest = of.next()?;
        if quiet(newest) {
            of.find(|c| !quiet(c)).or(Some(newest))
        } else {
            Some(newest)
        }
    };
    match (pick(PathClass::Lan), pick(PathClass::Vpn)) {
        (Some(lan), Some(vpn)) => {
            let close = match (lan.rtt_us(), vpn.rtt_us()) {
                (Some(lan), Some(vpn)) => lan <= vpn * 3 / 2 + 2000,
                _ => true,
            };
            let lan_wins = if quiet(lan) == quiet(vpn) {
                close
            } else {
                quiet(vpn)
            };
            Some(if lan_wins { lan } else { vpn }.clone())
        }
        (a, b) => a.or(b).cloned(),
    }
}
