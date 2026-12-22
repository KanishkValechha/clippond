//! One paired device: its connections, the timers that keep them honest, and
//! the clip on its way there.
//!
//! Everything about a device sits behind one lock. The supervisor looks at the
//! whole of it each time it wakes, does what is due and sleeps until the next
//! thing. Nothing depends on having seen a particular event.

use crate::{
    api::{self, Delivery, Device, DeviceState, Event, RefusedBecause, Stage, Unreachable},
    clip::{self, OutClip, Rank, STALE_MS, Told, Verdict},
    engine::Core,
    identity::DeviceId,
    link::{self, Frames, Greeted, Heard, Incoming, Latch, Link, Receipt},
    lock,
    members::Member,
    net::{PathAddr, PathClass},
    tls,
    wire::{self, AckKind, Leaving, Msg, Refusal},
};
use bytes::Bytes;
use clipsync_clipboard::{ClipData, ClipId};
use std::{
    collections::VecDeque,
    io,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    sync::Notify,
    task::{AbortHandle, JoinSet},
    time::{Instant, timeout},
};

pub(crate) struct Peer {
    pub id: DeviceId,
    tls: Arc<rustls::ClientConfig>,
    wake: Arc<Notify>,
    pub gone: Latch,
    state: Mutex<State>,
}

struct State {
    /// Every open connection, newest last.
    links: Vec<Arc<Link>>,
    session: Option<u64>,
    slots: [Slot; 3],
    /// Attempts at addresses that discovery has just come up with, beside the
    /// ones in the slots.
    tips: Vec<Tip>,
    next_tip: Instant,
    /// What discovery says now and we have tried.
    tried: Vec<PathAddr>,
    paused: bool,
    /// It doesn't know yet what is on its clipboard, and will say when it does.
    looking: bool,
    /// What it holds, as far as we know.
    theirs: Option<Theirs>,
    said_goodbye: Option<Leaving>,
    /// Connections in a row that broke soon after they were made.
    short_lived: u32,
    /// When the last connection went, or when we first started looking.
    alone_since: Instant,
    last_contact_ms: Option<u64>,
    /// The current clip, while it is on its way there. Never any other clip.
    out: Option<Outgoing>,
    /// How the last clip meant for it is doing. The user still wants to know
    /// when there is nothing left to send.
    delivery: Option<(Rank, Delivery)>,
    /// A large clip on its way here, and the connection it comes by. One for
    /// the whole device, however many connections it opens.
    incoming: Option<(u64, Incoming)>,
    shown: DeviceState,
    shown_rtt: Option<(u64, u64)>,
    shown_contact: Option<u64>,
    /// When the supervisor plans to look again.
    next_look: Instant,
}

#[derive(Clone, Copy)]
struct Theirs {
    told: Told,
    /// When it said so, by the boot clock.
    at: u64,
}

impl Theirs {
    fn age_ms(&self, now: u64) -> u64 {
        self.told.age_ms.saturating_add(now.saturating_sub(self.at))
    }
}

/// What the user is told about a clip that has nowhere to go yet.
fn unsettled(d: Delivery) -> bool {
    matches!(
        d,
        Delivery::Waiting | Delivery::Sending { .. } | Delivery::Retrying
    )
}

/// Slots 0 and 1 hold one connection for each kind of route. Slot 2 is for
/// large clips.
const BULK: usize = 2;
fn slot_of(class: PathClass) -> usize {
    match class {
        PathClass::Lan => 0,
        PathClass::Vpn => 1,
    }
}

struct Slot {
    failures: u32,
    next: Instant,
    dial: Option<Dial>,
    /// Earlier attempts that have had no answer yet, though it was time for a
    /// fresh one.
    late: Vec<Dial>,
    /// Dial even though there is a connection, because it may be dead.
    fresh: bool,
    trouble: Trouble,
    /// Times in a row that it refused our key. Counted for each route, because
    /// both are tried at the same moment.
    refusals: u32,
}

impl Slot {
    fn take_dials(&mut self) -> impl Iterator<Item = Dial> {
        self.late.drain(..).chain(self.dial.take())
    }
    /// Once can happen to a device that was only just paired.
    fn is_untrusted(&self) -> bool {
        self.refusals >= 2
    }
}

struct Dial {
    number: u64,
    started: Instant,
    task: AbortHandle,
}

struct Tip {
    slot: usize,
    dial: Dial,
}

/// How many connections of one kind may be open. Two while one replaces another.
const MAX_ALIKE: usize = 2;
/// A clip from a third device reaches the others by itself. Only if one still
/// lacks it after this long do we pass it on.
const PASS_ON_AFTER_MS: u64 = 2000;

/// Every attempt gets this long, so that kicks arriving often can't end each
/// one just before it succeeds.
const DIAL_AT_LEAST: Duration = Duration::from_millis(250);
/// Anybody can make discovery say anything, so what it says gets few dials and
/// takes nothing away from the others.
const TIP_EVERY: Duration = Duration::from_secs(1);
/// Attempts of one sort under way at a time: those that discovery caused, and
/// those of each slot.
const AT_ONCE: usize = 3;

struct Outgoing {
    clip: Arc<OutClip>,
    /// Push it without waiting to be asked.
    eager: bool,
    /// The device asked for the content.
    wanted: bool,
    /// The connections it went out on.
    tried: Vec<u64>,
    sent_at: Instant,
    hedged: bool,
    push: Option<Arc<Push>>,
}

impl Outgoing {
    fn needs_push(&self) -> bool {
        let m = &self.clip.meta;
        !m.is_small() && (self.wanted || (self.eager && m.size() <= wire::PUSH_MAX))
    }
    fn cancel_push(&mut self) {
        if let Some(p) = self.push.take() {
            p.cancelled.store(true, Relaxed);
        }
    }
}

impl Drop for Outgoing {
    fn drop(&mut self) {
        self.cancel_push();
    }
}

/// A large clip being written to the bulk connection.
struct Push {
    link: Arc<Link>,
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
    fn is_over(&self) -> bool {
        let answered = || lock(&self.marks).unanswered.is_empty();
        !self.link.is_open() || (self.written.load(Relaxed) && answered())
    }
    /// Since when nothing has arrived, though something should.
    fn waiting_since(&self) -> Option<Instant> {
        let m = lock(&self.marks);
        (!m.unanswered.is_empty()).then_some(m.since)
    }
}

/// Why a device can't be reached. The most telling one is shown.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Trouble {
    None,
    NoAnswer,
    NotRunning,
    /// Something is there, and ended the connection before greeting us.
    HungUp,
    WrongDevice,
    Version,
    NotTrusted,
}

impl Trouble {
    /// Nobody there took up our time or had to give up any, so trying again
    /// soon bothers nobody.
    fn is_absence(self) -> bool {
        matches!(self, Self::None | Self::NoAnswer | Self::NotRunning)
    }

    fn from_error(e: io::Error) -> Self {
        use io::ErrorKind::{
            BrokenPipe, ConnectionAborted, ConnectionRefused, ConnectionReset, InvalidData,
            UnexpectedEof,
        };
        use rustls::{AlertDescription, Error};
        match e.get_ref().and_then(|e| e.downcast_ref::<Error>()) {
            Some(Error::AlertReceived(AlertDescription::NoApplicationProtocol)) => Self::Version,
            Some(Error::AlertReceived(AlertDescription::AccessDenied)) => Self::NotTrusted,
            Some(Error::InvalidCertificate(_)) => Self::WrongDevice,
            _ => match e.kind() {
                ConnectionRefused => Self::NotRunning,
                UnexpectedEof | ConnectionReset | ConnectionAborted | BrokenPipe | InvalidData => {
                    Self::HungUp
                }
                _ => Self::NoAnswer,
            },
        }
    }

    fn shown(self) -> Unreachable {
        match self {
            Self::None | Self::NoAnswer | Self::HungUp => Unreachable::NoAnswer,
            Self::NotRunning => Unreachable::NotRunning,
            Self::WrongDevice => Unreachable::WrongDevice,
            Self::Version => Unreachable::Version,
            Self::NotTrusted => Unreachable::NotTrusted,
        }
    }
}

/// One connection attempt. However its task ends, the next one gets planned.
struct Attempt {
    core: Arc<Core>,
    peer: Arc<Peer>,
    slot: usize,
    number: u64,
    trouble: Trouble,
}

impl Drop for Attempt {
    fn drop(&mut self) {
        self.peer
            .dial_failed(&self.core, self.slot, self.number, self.trouble);
    }
}

/// The connection to use now, leaving out `except`. One that is answering
/// comes first, then the quicker one. The LAN wins when it is close, but never
/// by name alone.
fn best(links: &[Arc<Link>], except: &[u64], hedge: Duration) -> Option<Arc<Link>> {
    let now = Instant::now();
    let quiet = |l: &Arc<Link>| l.silent_for(now).is_some_and(|d| d > hedge);
    // Two of one kind share a route, so the newer is the safer choice.
    let pick = |class| {
        let mut of = links
            .iter()
            .rev()
            .filter(|l| !l.bulk && l.class == class && l.is_open() && !except.contains(&l.id));
        let newest = of.next()?;
        if quiet(newest) {
            of.find(|l| !quiet(l)).or(Some(newest))
        } else {
            Some(newest)
        }
    };
    match (pick(PathClass::Lan), pick(PathClass::Vpn)) {
        (Some(lan), Some(vpn)) => {
            let close = match (lan.rtt_us(), vpn.rtt_us()) {
                (Some(l), Some(v)) => l <= v * 3 / 2 + 2000,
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

impl State {
    fn connected(&self) -> bool {
        self.links.iter().any(|l| !l.bulk)
    }
    fn note_contact(&mut self, l: &Link) {
        self.last_contact_ms = self.last_contact_ms.max(Some(l.heard.wall_ms()));
    }
    /// The first loss is retried at once. A peer that keeps hanging up must not
    /// have us dialling in a tight loop.
    fn retry_after_loss(&mut self, since: Instant, core: &Core, which: impl Fn(usize) -> bool) {
        let now = Instant::now();
        let young = now - since < core.timings.settled;
        self.short_lived = if young { self.short_lived + 1 } else { 0 };
        let wait = match self.short_lived {
            0 | 1 => Duration::ZERO,
            n => vary(core.timings.retry_after(n - 1)),
        };
        for (_, s) in self.slots.iter_mut().enumerate().filter(|(i, _)| which(*i)) {
            s.next = now + wait;
        }
    }
    /// How often to start a fresh attempt, if it was here until just now.
    /// Nobody tells us when the way there works again.
    fn eager(&self, core: &Core) -> Option<Duration> {
        let lost = !self.connected() && self.said_goodbye.is_none();
        (lost && self.alone_since.elapsed() < core.eager_for()).then_some(core.timings.eager_every)
    }
    fn stop_dialling(&mut self) {
        let tips = self.tips.drain(..).map(|t| t.dial);
        for d in tips.chain(self.slots.iter_mut().flat_map(Slot::take_dials)) {
            d.task.abort();
        }
    }
    fn is_untrusted(&self) -> bool {
        self.slots[..BULK].iter().any(Slot::is_untrusted)
    }
    fn drop_links(&mut self) {
        for l in std::mem::take(&mut self.links) {
            self.note_contact(&l);
            l.close();
        }
        self.alone();
    }
    /// The last connection has gone. What happens next is decided afresh when
    /// there is another.
    fn alone(&mut self) {
        self.alone_since = Instant::now();
        self.theirs = None;
        self.incoming = None;
        self.stop_sending();
    }
    /// It says whether it takes part. If not, it has stopped sending halfway.
    fn takes_part(&mut self, paused: bool, looking: bool) {
        (self.paused, self.looking) = (paused, looking);
        if paused || looking {
            self.incoming = None;
        }
    }
    fn stop_sending(&mut self) {
        self.out = None;
        if let Some((_, d)) = self.delivery.as_mut().filter(|(_, d)| unsettled(*d)) {
            *d = Delivery::Waiting;
        }
    }
    fn settle(&mut self, clip: Rank, d: Delivery) {
        self.out = None;
        self.delivery = Some((clip, d));
    }
}

impl Peer {
    pub fn new(core: &Core, id: DeviceId) -> Arc<Self> {
        let now = Instant::now();
        let slot = || Slot {
            failures: 0,
            next: now,
            dial: None,
            late: Vec::new(),
            fresh: false,
            trouble: Trouble::None,
            refusals: 0,
        };
        Arc::new(Self {
            id,
            tls: core.tls.client_sync(id),
            wake: Arc::default(),
            gone: Latch::new(),
            state: Mutex::new(State {
                links: Vec::new(),
                session: None,
                slots: [slot(), slot(), slot()],
                tips: Vec::new(),
                next_tip: now,
                tried: Vec::new(),
                paused: false,
                looking: false,
                theirs: None,
                said_goodbye: None,
                short_lived: 0,
                alone_since: now,
                last_contact_ms: None,
                out: None,
                delivery: None,
                incoming: None,
                shown: DeviceState::Reconnecting,
                shown_rtt: None,
                shown_contact: None,
                next_look: now,
            }),
        })
    }

    pub fn heard(&self, core: &Core) -> Arc<Heard> {
        Heard::new(core.clock.clone(), self.wake.clone())
    }

    /// Keeps the device looked after until it is removed.
    pub async fn supervise(self: Arc<Self>, core: Arc<Core>) {
        loop {
            let (me, c) = (self.clone(), core.clone());
            let run = tokio::spawn(async move {
                loop {
                    let next = me.look(&c);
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

    /// Does everything that is due, and says when to look again.
    fn look(self: &Arc<Self>, core: &Arc<Core>) -> Instant {
        let now = Instant::now();
        let t = &core.timings;
        let mut next = now + Duration::from_secs(60);
        let mut soon = |at: Instant| {
            if at > now {
                next = next.min(at);
            }
        };
        let mut guard = lock(&self.state);
        let st = &mut *guard;
        if self.gone.is_set() || core.is_asleep() {
            st.next_look = next;
            return next;
        }

        let mut dead = Vec::new();
        let push = st.out.as_ref().and_then(|o| o.push.as_ref());
        let push = push.and_then(|p| Some((p.link.id, p.waiting_since()?)));
        for l in &st.links {
            // Here it is not enough that the other side says something.
            if let Some((_, since)) = push.filter(|(on, _)| *on == l.id) {
                if now >= since + t.stall {
                    dead.push(l.clone());
                    continue;
                }
                soon(since + t.stall);
            }
            if let Some((since, limit)) = l.waiting() {
                if now >= since + limit {
                    dead.push(l.clone());
                    continue;
                }
                if now >= since + t.overdue {
                    l.mark_late();
                }
                soon(since + t.hedge);
                soon(since + t.overdue);
                soon(since + limit);
            } else {
                let due = l.heard.at() + core.ping_every();
                if now >= due {
                    core.door.seen(self.id, l.with);
                    ping(core, l, t.ping_timeout);
                    soon(now + t.overdue);
                } else {
                    soon(due);
                }
            }
        }
        for d in dead {
            // A route that stopped carrying one connection carries none.
            let same_route =
                |o: &&Arc<Link>| o.id == d.id || (o.bulk && !d.bulk && o.class == d.class);
            for l in st
                .links
                .iter()
                .filter(same_route)
                .cloned()
                .collect::<Vec<_>>()
            {
                self.lose(core, st, &l);
            }
        }

        let connected = st.connected();
        let eager = st.eager(core);
        let addrs = core.addrs_of(&self.id);
        let found = core.found_of(&self.id);
        st.tried.retain(|a| found.contains(a));
        let of = |class| {
            addrs
                .iter()
                .filter(|a| a.class == class)
                .copied()
                .collect::<Vec<_>>()
        };
        for class in [PathClass::Lan, PathClass::Vpn] {
            let have = st.links.iter().any(|l| !l.bulk && l.class == class);
            let slot = slot_of(class);
            let s = &mut st.slots[slot];
            if have && !s.fresh {
                continue;
            }
            // When there is no room, the end of one wakes us.
            if let Some(every) = eager
                && s.trouble.is_absence()
                && s.late.len() + 1 < AT_ONCE
                && let Some(started) = s.dial.as_ref().map(|d| d.started)
            {
                if now >= started + every {
                    s.late.extend(s.dial.take());
                } else {
                    soon(started + every);
                }
            }
            if s.dial.is_none() {
                let addrs = of(class);
                if addrs.is_empty() {
                    continue;
                }
                if now >= s.next {
                    st.tried.extend(&addrs);
                    self.start_dial(core, st, slot, addrs);
                    if let Some(every) = eager {
                        soon(now + every);
                    }
                    continue;
                }
                soon(s.next);
            }
            let untried = |a: &&PathAddr| a.class == class && !st.tried.contains(a);
            let new: Vec<_> = found.iter().filter(untried).copied().collect();
            // When there is no room, the end of a tip wakes us.
            if new.is_empty() || st.tips.len() >= AT_ONCE {
            } else if now >= st.next_tip {
                st.next_tip = now + TIP_EVERY;
                soon(st.next_tip);
                st.tried.extend(&new);
                let dial = self.dial(core, slot, new);
                st.tips.push(Tip { slot, dial });
            } else {
                soon(st.next_tip);
            }
        }

        if st.slots[BULK].dial.is_none()
            && !st.links.iter().any(|l| l.bulk)
            && let Some(best) = best(&st.links, &[], t.hedge)
        {
            // Whoever dialled opens it, unless there is something to send now.
            let addrs = match best.dialled {
                Some(addr) => vec![PathAddr {
                    class: best.class,
                    addr,
                }],
                None if st.out.as_ref().is_some_and(Outgoing::needs_push) => of(best.class),
                None => Vec::new(),
            };
            if addrs.is_empty() {
            } else if now >= st.slots[BULK].next {
                self.start_dial(core, st, BULK, addrs);
            } else {
                soon(st.slots[BULK].next);
            }
        }
        self.share(core, st, None, false);
        self.start_push(core, st);

        if let Some(o) = &mut st.out
            && o.clip.meta.is_small()
        {
            if now >= o.sent_at + t.send_timeout {
                st.delivery = Some((o.clip.meta.rank(), Delivery::Retrying));
            }
            soon(o.sent_at + t.send_timeout);
            soon(o.sent_at + t.hedge);
            if !o.hedged && now >= o.sent_at + t.hedge {
                o.hedged = true;
                if !self.transmit(core, st, None) {
                    // No spare to try it on, so look for another way there.
                    for s in &mut st.slots[..BULK] {
                        s.fresh = true;
                        s.next = now;
                    }
                    self.wake.notify_one();
                }
            }
        }

        if !connected {
            soon(st.alone_since + t.reconnecting);
        }
        self.show(core, st);
        st.next_look = next;
        next
    }

    // Connecting

    fn start_dial(
        self: &Arc<Self>,
        core: &Arc<Core>,
        st: &mut State,
        slot: usize,
        addrs: Vec<PathAddr>,
    ) {
        let dial = self.dial(core, slot, addrs);
        let s = &mut st.slots[slot];
        s.fresh = false;
        s.dial = Some(dial);
    }

    fn dial(self: &Arc<Self>, core: &Arc<Core>, slot: usize, addrs: Vec<PathAddr>) -> Dial {
        let number = core.next_number();
        let (core2, peer) = (core.clone(), self.clone());
        let task = core.spawn(async move {
            // Made in here, because a runtime that is shutting down drops new
            // tasks on the spot, and our caller holds the lock this needs.
            let mut attempt = Attempt {
                core: core2,
                peer,
                slot,
                number,
                trouble: Trouble::NoAnswer,
            };
            match first_answer(&attempt.core, &attempt.peer, addrs).await {
                Ok(g) => attempt
                    .peer
                    .adopt(&attempt.core, g, slot == BULK, Some(number)),
                Err(t) => attempt.trouble = t,
            }
        });
        Dial {
            number,
            started: Instant::now(),
            task,
        }
    }

    /// Does nothing if the attempt succeeded or has been replaced.
    fn dial_failed(&self, core: &Core, slot: usize, number: u64, trouble: Trouble) {
        let mut st = lock(&self.state);
        let connected = st.connected();
        if let Some(i) = st.tips.iter().position(|t| t.dial.number == number) {
            // It was one more try, so it says nothing about the next.
            st.tips.remove(i);
            self.wake.notify_one();
            return;
        }
        let eager = st.eager(core);
        let s = &mut st.slots[slot];
        let late = s.late.iter().position(|d| d.number == number);
        let dial = s.dial.take_if(|d| d.number == number);
        if let Some(i) = late {
            s.late.remove(i);
        } else if dial.is_none() {
            return;
        }
        s.trouble = trouble;
        s.refusals = if trouble == Trouble::NotTrusted {
            s.refusals + 1
        } else {
            0
        };
        let mut wait = if connected && slot != BULK {
            core.timings.spare_retry
        } else {
            core.timings.retry_after(s.failures + 1)
        };
        match eager.filter(|every| s.trouble.is_absence() && wait > *every) {
            // Not counted, or one that comes back and hangs up once would meet
            // the longest wait straight away.
            Some(every) => wait = every,
            None => s.failures += 1,
        }
        // If it was late, a fresh one is under way or planned.
        if let Some(d) = dial {
            // Counted from the start, because an attempt can take seconds to fail.
            s.next = d.started + vary(wait);
        }
        drop(st);
        self.wake.notify_one();
    }

    /// Something changed, so waiting longer makes no sense. `fresh` dials even
    /// beside connections that seem fine.
    pub fn kick(&self, core: &Core, fresh: bool, probe: Option<Duration>) {
        let now = Instant::now();
        let mut st = lock(&self.state);
        st.short_lived = 0;
        if fresh {
            st.stop_dialling();
        }
        for s in &mut st.slots {
            s.failures = 0;
            s.next = now;
            s.fresh |= fresh;
            // An attempt under way may be stuck on a network that has gone.
            let stuck = s.dial.take_if(|d| now - d.started > DIAL_AT_LEAST);
            for d in s.late.drain(..).chain(stuck) {
                d.task.abort();
            }
        }
        if let Some(limit) = probe {
            for l in &st.links {
                ping(core, l, limit);
            }
        }
        drop(st);
        self.wake.notify_one();
    }

    /// Discovery has another address to try.
    pub fn found(&self) {
        self.wake.notify_one();
    }

    /// We were asleep, or stopped, so none of them can be relied on.
    pub fn drop_links(&self) {
        let mut st = lock(&self.state);
        st.drop_links();
        st.short_lived = 0;
    }

    fn lets_in(&self, core: &Core, st: &State, session: u64) -> bool {
        // Or it quit while this connection was being made.
        let quit = st.said_goodbye == Some(Leaving::Quitting) && st.session == Some(session);
        !self.gone.is_set() && !core.is_asleep() && !quit
    }

    /// Takes on a connection whose other side has greeted us. `own` is the
    /// attempt that made it, if we did.
    pub fn adopt(self: &Arc<Self>, core: &Arc<Core>, g: Greeted, bulk: bool, own: Option<u64>) {
        if core.stops() != g.stops {
            return;
        }
        let h = &g.theirs;
        let session = h.session;
        // Asked twice, as nothing that follows may happen with this lock held,
        // nor on the word of somebody who has been removed.
        if !self.lets_in(core, &lock(&self.state), session) {
            return;
        }
        core.told_the_time(h.clock_ms);
        // The greetings on control connections say the same, and news follows on
        // those. This one may be older.
        let mut told = None;
        if !bulk {
            core.learn(
                &self.id,
                &h.name,
                &h.addrs,
                Some((&h.platform, &h.discovery_id)),
            );
            told = h.clip.as_ref().and_then(|c| core.told_of(c));
        }
        let (paused, looking, greeted) = (h.paused, is_looking(h), g.greeted);
        let (link, frames) = Link::new(core.next_number(), bulk, g);
        core.door.seen(self.id, link.with);

        let mut guard = lock(&self.state);
        let st = &mut *guard;
        if !self.lets_in(core, st, session) {
            return;
        }
        if st.session != Some(session) {
            // It restarted, so everything older leads to a dead process.
            if let Some(young) = st.links.iter().map(|l| l.since).max() {
                st.retry_after_loss(young, core, |_| true);
            }
            st.drop_links();
            st.session = Some(session);
            st.delivery = None;
        }
        let slot = if bulk { BULK } else { slot_of(link.class) };
        // Both sides may have dialled at once. One of them has to choose, or
        // each could close the connection the other kept. The other waits to be
        // told, but not for ever.
        let same = |l: &Arc<Link>| l.bulk == bulk && (bulk || l.class == link.class);
        let keep = if core.me < self.id { 0 } else { MAX_ALIKE - 1 };
        let mut extra = st
            .links
            .iter()
            .filter(|l| same(l))
            .count()
            .saturating_sub(keep);
        // The oldest come first.
        for l in st
            .links
            .extract_if(.., |l| same(l) && take_one(&mut extra))
            .collect::<Vec<_>>()
        {
            st.note_contact(&l);
            st.incoming.take_if(|(by, _)| *by == l.id);
            l.finish(Leaving::Duplicate);
        }
        st.links.push(link.clone());
        st.said_goodbye = None;
        if !bulk {
            st.takes_part(paused, looking);
        }
        let now = Instant::now();
        for (i, s) in st.slots.iter_mut().enumerate() {
            s.trouble = Trouble::None;
            s.refusals = 0;
            s.failures = 0;
            if i != slot {
                // It is there now, so try the rest at once, unless it has been
                // coming and going.
                if st.short_lived <= 1 {
                    s.next = now;
                }
            } else {
                for d in s.take_dials().filter(|d| own != Some(d.number)) {
                    d.task.abort();
                }
            }
        }
        for t in st.tips.extract_if(.., |t| t.slot == slot) {
            if own != Some(t.dial.number) {
                t.dial.task.abort();
            }
        }

        if !greeted {
            link.send_msg(Msg::Hello(core.hello(bulk, link.class == PathClass::Vpn)));
        }
        ping(core, &link, core.timings.ping_timeout);
        if bulk {
            self.start_push(core, st);
        } else {
            link.send_msg(Msg::Members(core.members_wire()));
            self.told(core, st, told, true, Some(&link));
            // Dialled because the last one went quiet with a clip on it.
            if st
                .out
                .as_ref()
                .is_some_and(|o| o.hedged && !o.tried.contains(&link.id))
            {
                self.transmit(core, st, Some(&link));
            }
        }
        self.show(core, st);
        drop(guard);
        core.spawn(self.clone().run(core.clone(), link, frames));
        self.wake.notify_one();
    }

    /// One task per connection. It reads, and writes what senders could not.
    async fn run(self: Arc<Self>, core: Arc<Core>, link: Arc<Link>, mut frames: Frames) {
        struct End(Arc<Peer>, Arc<Core>, Arc<Link>);
        impl Drop for End {
            fn drop(&mut self) {
                let Self(peer, core, link) = self;
                peer.lose(core, &mut lock(&peer.state), link);
                link.ended.set();
                peer.wake.notify_one();
            }
        }
        let _end = End(self.clone(), core.clone(), link.clone());
        let read = async {
            // Any error ends this connection and nothing else.
            while let Ok(frame) = frames.next().await {
                if core.stops() != link.stops {
                    return;
                }
                let Ok(msg) = wire::decode(frame) else { return };
                // A message this version does not know.
                let Some(msg) = msg else { continue };
                match self.handle(&core, &link, msg) {
                    Ok(None) => {}
                    Ok(Some(done)) => self.unpack(&core, done).await,
                    Err(Broken) => return,
                }
            }
        };
        tokio::select! {
            biased;
            () = link.write_loop(core.timings.linger) => {}
            () = read => {}
        }
    }

    /// Forgets a connection that has ended or stopped answering.
    fn lose(&self, core: &Core, st: &mut State, link: &Arc<Link>) {
        link.close();
        let Some(at) = st.links.iter().position(|l| l.id == link.id) else {
            return;
        };
        st.links.remove(at);
        st.note_contact(link);
        let connected = st.connected();
        let own = if link.bulk { BULK } else { slot_of(link.class) };
        st.retry_after_loss(link.since, core, |slot| slot == own || !connected);
        st.incoming.take_if(|(by, _)| *by == link.id);
        if !connected {
            if !link.bulk {
                st.alone();
            }
        } else if let Some(o) = &mut st.out {
            if o.push.as_ref().is_some_and(|p| p.link.id == link.id) {
                o.cancel_push();
            }
            if o.tried.contains(&link.id) {
                self.transmit(core, st, None);
            }
        }
        self.show(core, st);
    }

    /// Lets go of everything without a word, to make room for a new pairing.
    pub fn retire(&self) {
        let mut st = lock(&self.state);
        self.gone.set();
        st.drop_links();
        st.stop_dialling();
    }

    /// Says a last thing on every connection and lets go of them.
    pub fn farewell(&self, core: &Core, why: Leaving, first: Option<Msg>) -> Vec<Arc<Link>> {
        let mut st = lock(&self.state);
        if why == Leaving::Removed {
            self.gone.set();
        }
        let links = std::mem::take(&mut st.links);
        for l in &links {
            st.note_contact(l);
            // On each of them, as the first goodbye it reads ends them all.
            if let Some(m) = &first {
                l.send_msg(m.clone());
            }
            l.finish(why);
        }
        st.stop_dialling();
        st.drop_links();
        self.show(core, &mut st);
        links
    }

    pub fn send_to_best(&self, core: &Core, m: Msg) {
        let st = lock(&self.state);
        if let Some(l) = best(&st.links, &[], core.timings.hedge) {
            l.send_msg(m);
        }
    }

    // Clips going out

    /// It says what it holds. `greeting` means that it has just connected or
    /// resumed, so what it answered before no longer counts.
    fn told(
        &self,
        core: &Core,
        st: &mut State,
        told: Option<Told>,
        greeting: bool,
        on: Option<&Arc<Link>>,
    ) {
        let now = core.clock.boot_ms();
        if let Some(t) = &told {
            lock(&core.sync).heard(t, now);
        }
        // It has gone on to something else, so the rest will never come.
        st.incoming
            .take_if(|(_, i)| told.is_some_and(|t| t.id != i.meta.id && t.rank() > i.meta.rank()));
        st.theirs = told.map(|told| Theirs { told, at: now });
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
        self.share(core, st, on, true);
        // It should have asked for the content by now, or have all of it. Start
        // over, whatever went wrong.
        if let Some(o) = st.out.as_mut().filter(|o| !o.clip.meta.is_small())
            && o.sent_at.elapsed() > core.timings.send_timeout
            && o.push.as_ref().is_none_or(|p| p.is_over())
        {
            (o.eager, o.wanted, o.push) = (false, false, None);
            o.sent_at = Instant::now();
            let again = best(&st.links, &[], core.timings.hedge);
            self.transmit(core, st, again.as_ref());
        }
    }

    /// Sends the current clip if this device holds something older. It looks
    /// only at how things are, so calling it too often does no harm. `pass_on`
    /// allows a clip that came from a third device.
    fn share(&self, core: &Core, st: &mut State, on: Option<&Arc<Link>>, pass_on: bool) {
        use Delivery::{OnClipboard, Received, Refused, Waiting};
        let refused = |reason| Refused { reason };
        let now = core.clock.boot_ms();
        let Some((ours, clip)) = core.to_share() else {
            return st.stop_sending();
        };
        let rank = ours.rank();
        st.out.take_if(|o| o.clip.meta.rank() != rank);
        let was = st.delivery.filter(|(r, _)| *r == rank).map(|(_, d)| d);
        let theirs = st.theirs.map(|t| t.told.rank());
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
        if ours.age_ms(now) > STALE_MS {
            return st.settle(rank, refused(RefusedBecause::TooOld));
        }
        if st.out.is_some()
            || matches!(was, Some(Refused { reason }) if reason != RefusedBecause::Paused)
        {
            return;
        }
        let from_here = clip.meta.origin == core.me;
        if !from_here && !(pass_on && now.saturating_sub(ours.here_since) >= PASS_ON_AFTER_MS) {
            return;
        }
        st.out = Some(Outgoing {
            // It has had this one before if it only has a new stamp.
            eager: from_here && st.delivery.is_none_or(|(r, _)| r.1 != rank.1),
            clip,
            wanted: false,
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

    /// Something else is on the clipboard here now.
    pub fn clip_changed(&self, core: &Core) {
        let mut st = lock(&self.state);
        self.share(core, &mut st, None, false);
        // Frees the memory of a transfer that has been overtaken, and says so.
        let ours = lock(&core.sync).current.as_ref().map(|c| c.rank());
        if let Some((by, i)) = st.incoming.take_if(|(_, i)| Some(i.meta.rank()) < ours) {
            self.refuse(core, &st, by, &i, Refusal::Older);
        }
    }

    fn refuse(&self, core: &Core, st: &State, by: u64, i: &Incoming, why: Refusal) {
        let link = st.links.iter().find(|l| l.id == by).cloned();
        if let Some(l) = link.or_else(|| best(&st.links, &[], core.timings.hedge)) {
            l.send_msg(i.receipt.ack(AckKind::Refused, why));
        }
    }

    /// Sends the outgoing clip on a connection it has not been on yet.
    fn transmit(&self, core: &Core, st: &mut State, on: Option<&Arc<Link>>) -> bool {
        let Some(o) = &mut st.out else { return false };
        let t = &core.timings;
        let Some(link) = on.cloned().or_else(|| best(&st.links, &o.tried, t.hedge)) else {
            return false;
        };
        // The ping goes first. A slow link needs a while for the clip, but
        // answers the ping at once if anybody is there.
        ping(core, &link, t.send_timeout);
        link.send([core.clip_frame(&o.clip)]);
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
        }
        o.sent_at = if o.tried.is_empty() { now } else { o.sent_at };
        if !o.tried.contains(&link.id) {
            o.tried.push(link.id);
        }
        // Wake the supervisor only if it would otherwise sleep too long, or has
        // to open the connection for large clips.
        if o.needs_push() || now + t.hedge < st.next_look {
            self.wake.notify_one();
        }
        true
    }

    fn start_push(&self, core: &Core, st: &mut State) {
        let Some(o) = &mut st.out else { return };
        if !o.needs_push() || o.push.as_ref().is_some_and(|p| p.link.is_open()) {
            return;
        }
        let Some(link) = st.links.iter().rev().find(|l| l.bulk && l.is_open()) else {
            return;
        };
        let push = Arc::new(Push {
            link: link.clone(),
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
            link.ping(core.time_and_clip(false).0, None, core.timings.send_timeout)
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

    /// Sharing here has been switched off.
    pub fn pause(&self, core: &Core) {
        let mut st = lock(&self.state);
        self.share(core, &mut st, None, false);
        if let Some((by, i)) = st.incoming.take() {
            self.refuse(core, &st, by, &i, Refusal::Paused);
        }
    }

    /// Sharing here has been switched back on, or we have found out what is on
    /// our clipboard. A new greeting says so, and the other side can compare.
    pub fn greet_again(&self, core: &Core) {
        let mut st = lock(&self.state);
        if let Some(l) = best(&st.links, &[], core.timings.hedge) {
            l.send_msg(Msg::Hello(core.hello(false, l.class == PathClass::Vpn)));
        }
        self.share(core, &mut st, None, true);
    }

    pub fn ask_for_last(&self, core: &Core) {
        let st = lock(&self.state);
        if let Some(l) = best(&st.links, &[], core.timings.hedge) {
            l.send_msg(Msg::Want(wire::Want { id: Vec::new() }));
        }
    }

    // Clips coming in

    pub fn is_receiving(&self, id: &ClipId, stall: Duration) -> bool {
        let coming = |i: &Incoming| i.meta.id == *id && i.at.elapsed() < stall;
        lock(&self.state)
            .incoming
            .as_ref()
            .is_some_and(|(_, i)| coming(i))
    }

    /// Answers on the connection the clip came by, or another if it has gone.
    pub fn answer(&self, core: &Core, to: &Receipt, kind: AckKind, refusal: Refusal) {
        let m = to.ack(kind, refusal);
        if to.link.is_open() {
            to.link.send_msg(m);
        } else {
            self.send_to_best(core, m);
        }
    }

    /// Answers a clip that needs no further work.
    pub fn decline(&self, core: &Core, to: &Receipt, verdict: Verdict) {
        let (kind, why) = match verdict {
            Verdict::Take | Verdict::Coming => (AckKind::Received, Refusal::None),
            Verdict::Have => (AckKind::Applied, Refusal::None),
            Verdict::No(why) => (AckKind::Refused, why),
        };
        self.answer(core, to, kind, why);
    }

    /// Checking 10 MB takes a few milliseconds, so it gets its own thread.
    async fn unpack(self: &Arc<Self>, core: &Arc<Core>, i: Incoming) {
        let Incoming {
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
        core.arrived(self, receipt, meta, copied_at, data);
    }

    // Messages

    /// What we know about the device, for as long as this connection has a say in
    /// it. It has none once it was given up, or once the device was removed or
    /// has restarted. One that we chose to close may still bring news, because
    /// the other side doesn't know that yet.
    fn heeding(&self, link: &Link) -> Option<MutexGuard<'_, State>> {
        let st = lock(&self.state);
        let ours = link.is_finishing() || st.links.iter().any(|l| l.id == link.id);
        (ours && !self.gone.is_set() && st.session == Some(link.session)).then_some(st)
    }

    fn handle(
        self: &Arc<Self>,
        core: &Arc<Core>,
        link: &Arc<Link>,
        msg: Msg,
    ) -> Result<Option<Incoming>, Broken> {
        if self.heeding(link).is_none() {
            return Err(Broken);
        }
        match msg {
            Msg::Ping(p) => {
                core.told_the_time(p.clock_ms);
                self.holds(core, link, p.clip.as_ref());
                let (clock_ms, clip) = core.time_and_clip(!link.bulk);
                link.send_msg(Msg::Pong(wire::Ping {
                    nonce: p.nonce,
                    clock_ms,
                    clip,
                }));
            }
            Msg::Pong(p) => {
                core.told_the_time(p.clock_ms);
                let real = link.pong(p.nonce);
                self.holds(core, link, p.clip.as_ref());
                if link.bulk && real {
                    self.arrived_up_to(link, p.nonce);
                }
                core.dirty.notify_one();
            }
            Msg::Clip(c) => return Ok(self.clip_in(core, link, c)),
            Msg::Chunk(c) => {
                let Some(mut st) = self.heeding(link) else {
                    return Err(Broken);
                };
                // It was refused or overtaken while the rest was on its way.
                let Some((_, i)) = st.incoming.as_mut().filter(|(by, _)| *by == link.id) else {
                    return Ok(None);
                };
                let end = i.got.len() as u64 + c.data.len() as u64;
                if c.offset != i.got.len() as u64 || c.data.is_empty() || end > i.meta.size() {
                    return Err(Broken);
                }
                i.got.extend_from_slice(&c.data);
                i.at = Instant::now();
                if end == i.meta.size() {
                    return Ok(st.incoming.take().map(|(_, i)| i));
                }
            }
            Msg::Ack(a) => self.acked(core, link, &a),
            Msg::Want(w) if w.id.is_empty() => core.wants_ours(),
            Msg::Want(w) => {
                let Some(mut st) = self.heeding(link) else {
                    return Err(Broken);
                };
                if let Some(o) = st.out.as_mut().filter(|o| o.clip.meta.id.0 == w.id[..]) {
                    o.wanted = true;
                    self.start_push(core, &mut st);
                    self.wake.notify_one();
                }
            }
            Msg::Members(m) => core.members_in(self, &m),
            Msg::Status(s) => {
                core.learn(&self.id, &s.name, &s.addrs, None);
                self.status_in(core, link, s.paused);
            }
            Msg::Hello(h) => {
                core.told_the_time(h.clock_ms);
                let told = h.clip.as_ref().and_then(|c| core.told_of(c));
                let Some(mut st) = self.heeding(link) else {
                    return Err(Broken);
                };
                if link.session != h.session {
                    return Err(Broken);
                }
                st.takes_part(h.paused, is_looking(&h));
                self.told(core, &mut st, told, true, None);
                core.dirty.notify_one();
            }
            Msg::Goodbye(g) => {
                self.goodbye(
                    core,
                    link,
                    Leaving::try_from(g.reason).unwrap_or(Leaving::Unknown),
                );
                return Err(Broken);
            }
        }
        Ok(None)
    }

    fn goodbye(&self, core: &Core, link: &Arc<Link>, why: Leaving) {
        let mut st = lock(&self.state);
        if why == Leaving::Duplicate {
            if let Some(at) = st.links.iter().position(|l| l.id == link.id) {
                st.links.remove(at);
                st.note_contact(link);
                // It chose another connection, so ours is not lost. Anything
                // unanswered goes again there, and repeats are harmless.
                if st.out.as_ref().is_some_and(|o| o.tried.contains(&link.id)) {
                    self.transmit(core, &mut st, None);
                }
                st.incoming.take_if(|(by, _)| *by == link.id);
                if !st.connected() {
                    st.alone();
                }
            }
            return;
        }
        if !st.links.iter().any(|l| l.id == link.id) {
            return;
        }
        st.drop_links();
        st.said_goodbye = Some(why);
        // It is leaving on purpose, so there is no hurry to try again.
        let last = Instant::now() + vary(core.timings.retry_after(u32::MAX));
        for s in &mut st.slots {
            s.failures = core.timings.retry.len() as u32;
            s.next = last;
        }
        self.show(core, &mut st);
    }

    /// What it says it holds, if it says so.
    fn holds(&self, core: &Core, link: &Link, clip: Option<&wire::ClipState>) {
        let Some(c) = clip else { return };
        let told = core.told_of(c);
        let mut st = lock(&self.state);
        if !st.links.iter().any(|l| l.id == link.id) {
            return;
        }
        // If that changed while we were connecting, its greeting was wrong.
        if (st.paused, st.looking) != (c.paused, c.looking) {
            st.takes_part(c.paused, c.looking);
            core.dirty.notify_one();
        }
        self.told(core, &mut st, told, false, None);
    }

    fn clip_in(&self, core: &Core, link: &Arc<Link>, c: wire::Clip) -> Option<Incoming> {
        let Some(mut meta) = clip::ClipMeta::from_wire(&c) else {
            // Perhaps a format from a newer version. No reason to hang up.
            link.send_msg(Msg::Ack(wire::Ack {
                id: c.id,
                kind: AckKind::Refused as i32,
                refusal: Refusal::Damaged as i32,
                stamp_ms: c.stamp_ms,
                stamp_counter: c.stamp_counter,
            }));
            return None;
        };
        let receipt = Receipt {
            link: link.clone(),
            id: meta.id,
            stamp: meta.stamp,
        };
        meta.stamp = core.believed(meta.stamp);
        let now = core.clock.boot_ms();
        let copied_at = now.saturating_sub(c.age_ms);
        {
            let mut st = self.heeding(link)?;
            if st.theirs.is_none_or(|t| t.told.rank() < meta.rank()) {
                let (id, stamp) = (meta.id, meta.stamp);
                let told = Told {
                    id,
                    stamp,
                    age_ms: c.age_ms,
                    private: false,
                };
                st.theirs = Some(Theirs { told, at: now });
            }
            // This connection has begun something else, or the clip got a later
            // stamp and is sent again.
            st.incoming.take_if(|(by, i)| {
                *by == link.id || (i.meta.id == meta.id && i.meta.stamp < meta.stamp)
            });
        }
        let at = Instant::now();
        if let Some(all) = c.inline {
            return Some(Incoming {
                meta,
                receipt,
                copied_at,
                got: all.into(),
                at,
            });
        }
        if !core.wanted(self, &receipt, &meta, c.age_ms) {
            return None;
        }
        if link.bulk {
            // Only an address range until bytes arrive to fill it.
            let got = bytes::BytesMut::with_capacity(meta.size() as usize);
            let i = Incoming {
                meta,
                receipt,
                copied_at,
                got,
                at,
            };
            self.heeding(link)?.incoming = Some((link.id, i));
        } else if !core.is_receiving(&meta.id) {
            link.send_msg(Msg::Want(wire::Want {
                id: meta.id.0.to_vec(),
            }));
        }
        None
    }

    fn acked(&self, core: &Core, link: &Link, a: &wire::Ack) {
        let Some(mut st) = self.heeding(link) else {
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
            Ok(AckKind::Received) if unsettled(d) => st.settle(rank, Delivery::Received),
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

    fn arrived_up_to(&self, link: &Link, nonce: u64) {
        let mut guard = lock(&self.state);
        let st = &mut *guard;
        let Some(p) = st.out.as_ref().and_then(|o| o.push.as_ref()) else {
            return;
        };
        let Some((_, Delivery::Sending { sent, .. })) = &mut st.delivery else {
            return;
        };
        if p.link.id != link.id {
            return;
        }
        let mut marks = lock(&p.marks);
        while let Some((_, at)) = marks.unanswered.pop_front_if(|(n, _)| *n <= nonce) {
            *sent = at;
            marks.since = Instant::now();
        }
    }

    fn status_in(&self, core: &Core, link: &Link, paused: bool) {
        let Some(mut st) = self.heeding(link) else {
            return;
        };
        let looking = st.looking;
        st.takes_part(paused, looking);
        self.share(core, &mut st, None, true);
        core.dirty.notify_one();
    }

    // What the user sees

    fn state_of(st: &State, core: &Core) -> DeviceState {
        let t = &core.timings;
        let now = Instant::now();
        let mut control = st.links.iter().filter(|l| !l.bulk).peekable();
        if control.peek().is_some() {
            let answering = control.any(|l| l.silent_for(now).is_none_or(|late| late < t.overdue));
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
        if !refused && now < st.alone_since + t.reconnecting {
            DeviceState::Reconnecting
        } else {
            DeviceState::NotReachable
        }
    }

    fn show(&self, core: &Core, st: &mut State) {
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
        let link = best(&st.links, &[], core.timings.hedge);
        st.show_numbers(link.as_deref());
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
        let has_older =
            |t: &Theirs| !t.told.private && Some(t.told.rank()) > ours && t.age_ms(now) > STALE_MS;
        Device {
            id: self.id,
            name: name.clone(),
            platform: m.platform.clone(),
            state: st.shown,
            reason: api::reason(st.shown, why, name),
            why,
            path: link.as_ref().map(|l| l.class),
            rtt_us: st.shown_rtt.map(|(_, us)| us),
            last_contact_ms: st.shown_contact,
            paused: st.paused,
            has_older_clip: st.theirs.as_ref().is_some_and(has_older),
            introduced_by: m.introduced_by,
            introduced: Vec::new(),
        }
    }

    pub fn is_connected(&self) -> bool {
        lock(&self.state).connected()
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
    fn show_numbers(&mut self, link: Option<&Link>) {
        let rtt = link.and_then(|l| Some((l.id, l.rtt_us()?)));
        let same = matches!((rtt, self.shown_rtt), (Some((l, new)), Some((m, old)))
            if l == m && new.abs_diff(old) <= (old / 2).max(2000));
        if !same {
            self.shown_rtt = rtt;
        }
        if self.shown != DeviceState::Connected || self.shown_contact.is_none() {
            let heard = self.links.iter().map(|l| l.heard.wall_ms()).max();
            self.shown_contact = heard.max(self.last_contact_ms);
        }
    }
}

/// Proof of life for a link, wrapped around what we hold.
fn ping(core: &Core, link: &Link, limit: Duration) {
    let (clock_ms, clip) = core.time_and_clip(!link.bulk);
    link.send([link.ping(clock_ms, clip, limit).1]);
}

/// True as many times as `left` says.
fn take_one(left: &mut usize) -> bool {
    let any = *left > 0;
    *left -= usize::from(any);
    any
}

/// The peer broke the protocol or is leaving. Either way this connection ends.
struct Broken;

/// Up to 20% sooner, so that devices which lost each other together don't stay
/// in step.
fn vary(d: Duration) -> Duration {
    d.mul_f64(0.8 + 0.2 * f64::from(getrandom::u32().unwrap_or(u32::MAX / 2)) / f64::from(u32::MAX))
}

fn is_looking(h: &wire::Hello) -> bool {
    h.clip.as_ref().is_some_and(|c| c.looking)
}

/// Dials every address at once. The first to prove the device's key and greet
/// us wins. We greet only the winner, so the device never counts the others.
async fn first_answer(
    core: &Arc<Core>,
    peer: &Arc<Peer>,
    addrs: Vec<PathAddr>,
) -> Result<Greeted, Trouble> {
    let mut trouble = Trouble::NoAnswer;
    let mut all = JoinSet::new();
    for to in addrs {
        let (core, peer) = (core.clone(), peer.clone());
        all.spawn(async move { answer(&core, &peer, to).await.map_err(Trouble::from_error) });
    }
    let race = async {
        while let Some(r) = all.join_next().await {
            match r {
                Ok(Ok(g)) => return Some(g),
                Ok(Err(t)) => trouble = trouble.max(t),
                Err(_) => {}
            }
        }
        None
    };
    match timeout(core.timings.dial, race).await {
        Ok(Some(g)) => Ok(g),
        _ => Err(trouble),
    }
}

async fn answer(core: &Core, peer: &Peer, to: PathAddr) -> io::Result<Greeted> {
    let stops = core.stops();
    let io = core.net.dial(to.addr).await?;
    let connector = tokio_rustls::TlsConnector::from(peer.tls.clone());
    let io = connector.connect(tls::server_name(), io).await?;
    let (mut frames, out) = link::split(io.into(), peer.heard(core));
    // In TLS 1.3 the handshake ends here before the other side has judged our
    // key, so nothing counts until it speaks.
    let theirs = frames.hello().await?;
    let (class, dialled, with) = (to.class, Some(to.addr), to.addr.ip());
    Ok(Greeted {
        frames,
        out,
        theirs,
        greeted: false,
        class,
        dialled,
        with,
        stops,
    })
}

async fn push_clip(push: Arc<Push>, first: [Bytes; 2], data: ClipData, stall: Duration) {
    let link = &push.link;
    let mut rest = clip::join(&data);
    link.send(first);
    let mut at = 0;
    while !rest.is_empty() && link.room().await {
        if push.cancelled.load(Relaxed) {
            return;
        }
        let part = rest.split_to(rest.len().min(wire::CHUNK));
        let [head, body] = link::chunk(at, part);
        at += body.len() as u64;
        // An answer after each part shows real progress, and tells a slow
        // connection from a stuck one.
        let (nonce, ping) = link.ping(0, None, stall);
        {
            let mut marks = lock(&push.marks);
            if marks.unanswered.is_empty() {
                marks.since = Instant::now();
            }
            marks.unanswered.push_back((nonce, at));
        }
        link.send([head, body, ping]);
    }
    push.written.store(true, Relaxed);
}
