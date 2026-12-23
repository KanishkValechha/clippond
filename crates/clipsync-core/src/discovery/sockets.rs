//! One socket for each interface, and what may go through it.

use super::{
    ASK_EVERY, SECOND,
    packets::{Advert, TTL},
};
use crate::{
    engine::Mdns,
    net::{self, PathClass},
};
use if_addrs::{IfAddr, Interface};
use socket2::{Domain, Protocol, SockRef, Socket, Type};
use std::{
    collections::{BTreeMap, HashMap},
    io,
    net::{Ipv4Addr, SocketAddrV4},
    time::Duration,
};
use tokio::{net::UdpSocket, time::Instant};

pub(super) const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);

/// Packets a second on one interface: those read, those about us that are
/// looked into, and how many of these may come from one sender. The system
/// drops what is not read, which costs us nothing.
pub(super) const MAX_READ: u32 = 1000;

pub(super) const MAX_PARSED: u32 = 200;
pub(super) const MAX_PARSED_FROM_ONE: u32 = 20;

/// Doubles with every failure, up to [`ASK_EVERY`].
pub(super) const RETRY: Duration = Duration::from_secs(30);

pub(super) const REFUSED_RETRY: Duration = Duration::from_secs(5);

/// A network interface to use.
#[derive(Clone, PartialEq, Debug)]
pub struct Iface {
    pub(super) index: u32,
    pub ip: Ipv4Addr,
    pub(super) mask: Ipv4Addr,
}

impl Iface {
    /// Whether an address belongs to the network there.
    pub fn has(&self, ip: Ipv4Addr) -> bool {
        let network = |a: Ipv4Addr| u32::from(a) & u32::from(self.mask);
        network(ip) == network(self.ip)
    }
}

pub(super) fn choose(mode: Mdns, all: &[Interface]) -> Vec<Iface> {
    let fits = |i: &&Interface| match mode {
        Mdns::Off => false,
        Mdns::On => net::classify(&i.name, i.ip()) == Some(PathClass::Lan),
        Mdns::LoopbackOnly => i.is_loopback(),
    };
    let mut spots = BTreeMap::new();
    for i in all.iter().filter(fits) {
        if let (IfAddr::V4(a), Some(index)) = (&i.addr, i.index) {
            spots.entry(index).or_insert(Iface {
                index,
                ip: a.ip,
                mask: a.netmask,
            });
        }
    }
    spots.into_values().collect()
}

/// Sends and hears on this one interface only.
fn open(iface: &Iface, port: u16) -> io::Result<UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_nonblocking(true)?;
    // The system's own mDNS service and every browser listen there too.
    s.set_reuse_address(true)?;
    #[cfg(unix)]
    s.set_reuse_port(true)?;
    #[cfg(target_vendor = "apple")]
    s.bind_device_by_index_v4(std::num::NonZeroU32::new(iface.index))?;
    // Or it would hear what any other program has joined.
    #[cfg(target_os = "linux")]
    s.set_multicast_all_v4(false)?;
    // After a flood, old noise must not keep us from hearing anything new.
    s.set_recv_buffer_size(1 << 16)?;
    s.set_multicast_if_v4(&iface.ip)?;
    s.set_multicast_ttl_v4(255)?;
    s.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port).into())?;
    s.join_multicast_v4(&GROUP, &iface.ip)?;
    UdpSocket::from_std(s.into())
}

/// Something that failed, and when to try again.
#[derive(Default)]
pub(super) struct Backoff {
    failures: u32,
    pub(super) retry_at: Option<Instant>,
}

impl Backoff {
    /// The user may allow it at any moment, and is waiting then.
    fn refused(&mut self, now: Instant) {
        self.retry_at.get_or_insert(now + REFUSED_RETRY);
    }
    pub(super) fn failed(&mut self, now: Instant) {
        if self.retry_at.is_none() {
            self.retry_at = Some(now + (RETRY * (1 << self.failures.min(8))).min(ASK_EVERY));
            self.failures += 1;
        }
    }
    pub(super) fn is_due(&mut self, now: Instant) -> bool {
        self.retry_at.take_if(|t| *t <= now).is_some()
    }
}

/// What was heard on one interface in the current second.
pub(super) struct Traffic {
    pub(super) since: Instant,
    pub(super) read: u32,
    pub(super) parsed: u32,
    /// No longer than `parsed`.
    pub(super) by: HashMap<Ipv4Addr, u32>,
}

impl Traffic {
    pub(super) fn new(since: Instant) -> Self {
        Self {
            since,
            read: 0,
            parsed: 0,
            by: HashMap::new(),
        }
    }
    /// Whether to look into one more from there.
    pub(super) fn admit(&mut self, from: Ipv4Addr) -> bool {
        if self.parsed >= MAX_PARSED {
            return false;
        }
        let n = self.by.entry(from).or_default();
        if *n >= MAX_PARSED_FROM_ONE {
            return false;
        }
        *n += 1;
        self.parsed += 1;
        true
    }
}

/// The socket of one interface, and when to announce ourselves there.
pub(super) struct IfaceSocket {
    pub(super) iface: Iface,
    pub(super) port: u16,
    pub(super) io: Option<UdpSocket>,
    pub(super) backoff: Backoff,
    /// The system doesn't let us send here.
    pub(super) refused: bool,
    pub(super) advert: Advert,
    /// When to announce it next, and how many times.
    pub(super) announce_at: Option<(Instant, u32)>,
    pub(super) announced_at: Option<Instant>,
    pub(super) traffic: Traffic,
}

impl IfaceSocket {
    pub(super) fn open(&mut self, now: Instant) {
        self.io = open(&self.iface, self.port).ok();
        if self.io.is_some() {
            self.announce(2, now);
        } else {
            self.failed(now);
        }
    }

    /// For any reason but a refusal.
    pub(super) fn failed(&mut self, now: Instant) {
        self.refused = false;
        self.backoff.failed(now);
    }

    /// At most once a second, however many ask. Everybody hears the answer.
    pub(super) fn announce(&mut self, times: u32, now: Instant) {
        let at = self.announced_at.map_or(now, |t| t + SECOND).max(soon(now));
        let (before, left) = self.announce_at.unwrap_or((at, 0));
        self.announce_at = Some((at.min(before), left.max(times)));
    }

    /// Reads nothing more until then.
    pub(super) fn paused_until(&self) -> Option<Instant> {
        (self.traffic.read >= MAX_READ).then(|| self.traffic.since + SECOND)
    }

    pub(super) fn send(&mut self, packet: simple_dns::Result<Vec<u8>>, now: Instant) {
        let (Some(io), Ok(packet)) = (&self.io, packet) else {
            return;
        };
        let to = SocketAddrV4::new(GROUP, self.port).into();
        match SockRef::from(io).send_to(&packet, &to) {
            Ok(_) => (self.backoff, self.refused) = (Backoff::default(), false),
            Err(e) => self.not_sent(&e, now),
        }
    }

    pub(super) fn not_sent(&mut self, e: &io::Error, now: Instant) {
        match e.kind() {
            // Busy. It is said again anyway.
            io::ErrorKind::WouldBlock => {}
            // A group is never out of reach on an interface that works. This is
            // what macOS says until the user has allowed the local network, and
            // the first time even before it has asked.
            io::ErrorKind::HostUnreachable => {
                self.refused = true;
                self.backoff.refused(now);
            }
            _ => self.failed(now),
        }
    }

    pub(super) fn on_time(&mut self, now: Instant) {
        if self.backoff.is_due(now) {
            self.open(now);
        }
        if self.paused_until().is_some_and(|t| t <= now) {
            self.traffic = Traffic::new(now);
        }
        if let Some((_, left)) = self.announce_at.take_if(|(at, _)| *at <= now) {
            self.announced_at = Some(now);
            if !self.advert.ips.is_empty() {
                self.send(self.advert.packet(TTL), now);
            }
            if left > 1 {
                self.announce(left - 1, now);
            }
        }
    }

    pub(super) fn next(&self) -> impl Iterator<Item = Instant> {
        let announce = self.announce_at.map(|(at, _)| at);
        [announce, self.paused_until(), self.backoff.retry_at]
            .into_iter()
            .flatten()
    }
}

/// A little later, so that not everybody answers at the same moment.
pub(super) fn soon(now: Instant) -> Instant {
    let n = getrandom::u32().unwrap_or_default() % 100;
    now + Duration::from_millis(20 + u64::from(n))
}
