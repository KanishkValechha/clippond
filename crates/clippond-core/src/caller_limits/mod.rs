//! Who may take up our time before proving who they are.
//!
//! Places are limited for each address and in total. When there are too many
//! callers, one from the address with the most of them makes room, or a few that
//! call without a break would push out one that calls once. Among those it is the
//! one who came first, because a device needs milliseconds for what a stranger
//! may drag out for seconds. So nobody can keep a paired device out by holding
//! places.

use crate::{identity::DeviceId, latch::Latch, lock};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv6Addr},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::Instant;

/// Failures from one address before it is ignored, all within this long of the
/// first. It is then ignored for as long again.
const MAX_FAILURES: u32 = 30;
const IGNORED_FOR: Duration = Duration::from_secs(60);
/// Addresses whose failures are remembered.
const MAX_FAILING: usize = 4096;
/// How long an address stays known as a paired device's.
const DEVICE_ADDR_FOR: Duration = Duration::from_secs(24 * 3600);
/// Known addresses for one device.
const MAX_DEVICE_ADDRS: usize = 8;

/// Where a caller comes from, as far as limits go.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Source {
    /// A paired device was here lately. Others may be behind the same address,
    /// but it is never ignored.
    Paired(IpAddr),
    /// One customer usually has a whole /64 of IPv6 addresses.
    Stranger(IpAddr),
}

/// Pairing has places of its own, so neither kind can crowd out the other.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CallerKind {
    Paired,
    Stranger,
    Pairing,
}

impl CallerKind {
    /// Places for each address, and in total.
    fn limits(self) -> (usize, usize) {
        match self {
            Self::Paired => (8, 64),
            Self::Stranger => (4, 32),
            Self::Pairing => (4, 8),
        }
    }
}

/// Somebody who has yet to prove anything.
struct Caller {
    number: u64,
    from: Source,
    kind: CallerKind,
    evicted: Arc<Latch>,
}

struct Failures {
    count: u32,
    since: Instant,
}

#[derive(Default)]
struct State {
    /// The longest here come first.
    callers: Vec<Caller>,
    next: u64,
    device_addrs: HashMap<DeviceId, Vec<(IpAddr, Instant)>>,
    failures: HashMap<Source, Failures>,
}

/// How many callers there may be at once, and who is ignored.
#[derive(Default)]
pub(crate) struct CallerLimits(Arc<Mutex<State>>);

/// Held during a handshake.
pub(crate) struct Permit {
    limits: Arc<Mutex<State>>,
    number: u64,
    from: Source,
    /// Set when somebody else needs the place.
    pub evicted: Arc<Latch>,
}

impl State {
    fn source(&self, ip: IpAddr) -> Source {
        let known = |(a, t): &(IpAddr, Instant)| *a == ip && t.elapsed() < DEVICE_ADDR_FOR;
        if self.device_addrs.values().flatten().any(known) {
            return Source::Paired(ip);
        }
        Source::Stranger(match ip {
            IpAddr::V6(a) => Ipv6Addr::from(u128::from(a) & !u128::from(u64::MAX)).into(),
            v4 => v4,
        })
    }

    /// Shows somebody out if there is one too many since `from` came.
    fn make_room(&mut self, kind: CallerKind, from: Source) {
        let (each, all) = kind.limits();
        let mut held = HashMap::<Source, usize>::new();
        for c in self.callers.iter().filter(|c| c.kind == kind) {
            *held.entry(c.from).or_default() += 1;
        }
        if held[&from] <= each && held.values().sum::<usize>() <= all {
            return;
        }
        let most = held.values().max().expect("somebody just came");
        let greedy = |c: &Caller| c.kind == kind && held[&c.from] == *most;
        let first = self.callers.iter().position(greedy).expect("just counted");
        self.callers.remove(first).evicted.set();
    }
}

impl CallerLimits {
    /// None if the address has misbehaved.
    pub fn admit(&self, ip: IpAddr) -> Option<Permit> {
        let mut st = lock(&self.0);
        let from = st.source(ip);
        let bad = |s: &Failures| s.count >= MAX_FAILURES && s.since.elapsed() < IGNORED_FOR;
        if st.failures.get(&from).is_some_and(bad) {
            return None;
        }
        let kind = match from {
            Source::Paired(_) => CallerKind::Paired,
            Source::Stranger(_) => CallerKind::Stranger,
        };
        let (number, evicted) = (st.next, Arc::new(Latch::new()));
        st.next += 1;
        st.callers.push(Caller {
            number,
            from,
            kind,
            evicted: evicted.clone(),
        });
        st.make_room(kind, from);
        Some(Permit {
            limits: self.0.clone(),
            number,
            from,
            evicted,
        })
    }

    /// A paired device has proved itself at this address.
    pub fn device_seen(&self, id: DeviceId, ip: IpAddr) {
        let mut st = lock(&self.0);
        let addrs = st.device_addrs.entry(id).or_default();
        addrs.retain(|(a, _)| *a != ip);
        if addrs.len() >= MAX_DEVICE_ADDRS {
            addrs.remove(0);
        }
        addrs.push((ip, Instant::now()));
    }

    pub fn forget(&self, id: &DeviceId) {
        lock(&self.0).device_addrs.remove(id);
    }
}

impl Permit {
    /// The caller wants to pair.
    pub fn wants_to_pair(&self) {
        let mut st = lock(&self.limits);
        if let Some(c) = st.callers.iter_mut().find(|c| c.number == self.number) {
            c.kind = CallerKind::Pairing;
            st.make_room(CallerKind::Pairing, self.from);
        }
    }

    pub fn succeeded(&self) {
        lock(&self.limits).failures.remove(&self.from);
    }

    pub fn misbehaved(&self) {
        if matches!(self.from, Source::Paired(_)) {
            return;
        }
        let mut st = lock(&self.limits);
        let all = &mut st.failures;
        if all.len() >= MAX_FAILING && !all.contains_key(&self.from) {
            all.retain(|_, s| s.since.elapsed() < IGNORED_FOR);
        }
        if all.len() >= MAX_FAILING && !all.contains_key(&self.from) {
            // Whoever has done the least. Many that fail once must not hide the
            // one that fails all the time.
            let least = all
                .iter()
                .min_by_key(|(_, s)| (s.count, s.since))
                .map(|(a, _)| *a);
            all.remove(&least.expect("it is full"));
        }
        let new = || Failures {
            count: 0,
            since: Instant::now(),
        };
        let s = all.entry(self.from).or_insert_with(new);
        if s.since.elapsed() >= IGNORED_FOR {
            *s = new();
        }
        s.count += 1;
        if s.count == MAX_FAILURES {
            // The minute of silence starts now.
            s.since = Instant::now();
        }
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        lock(&self.limits)
            .callers
            .retain(|g| g.number != self.number);
    }
}

#[cfg(test)]
mod tests;
