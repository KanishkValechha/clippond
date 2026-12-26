//! Finds other devices on the local network, and lets them find this one, with
//! multicast DNS (RFC 6762 and 6763).
//!
//! Only IPv4, as every LAN has that, and paired devices tell each other their
//! other addresses. Everything heard is hostile until TLS or a pairing says
//! otherwise, so what is kept has a limit and a time that nobody else can
//! choose. What each sender address says is kept apart, though such an address can
//! be forged.

mod nearby;
mod packets;
mod sockets;
#[cfg(test)]
mod tests;

pub use packets::{Advert, MAX_ADDRS};
pub use sockets::Iface;

use crate::{
    api::Nearby,
    engine::{Core, Mdns},
    latch::Latch,
    net::PathAddr,
};
use if_addrs::Interface;
use nearby::{Known, PUBLISH_EVERY, Source};
use packets::{MAX_PACKET, Message, is_about_us, parse, question};
use sockets::{Backoff, IfaceSocket, Traffic, choose, soon};
use std::{
    collections::BTreeMap, future::poll_fn, io, net::SocketAddr, sync::Arc, task::Poll,
    time::Duration,
};
use tokio::{
    io::ReadBuf,
    sync::Notify,
    time::{Instant, sleep_until},
};

pub const PORT: u16 = 5353;

/// No host name has a slash, so nothing the user types can mean a key.
pub const KEY_PREFIX: &str = "nearby/";

const SECOND: Duration = Duration::from_secs(1);

/// How often to ask who is there. The engine forgets addresses after ten
/// minutes, so one lost answer does no harm.
const ASK_EVERY: Duration = Duration::from_secs(240);

/// Whoever is still here after a change of network says so within this time.
const CONFIRM: Duration = Duration::from_secs(5);

/// How the engine reaches the task.
pub(crate) struct Signals {
    /// The interfaces may have changed.
    pub rescan: Notify,
    pub quit: Latch,
    /// It has said goodbye, or never ran.
    pub done: Latch,
}

impl Signals {
    pub fn new() -> Self {
        Self {
            rescan: Notify::new(),
            quit: Latch::new(),
            done: Latch::new(),
        }
    }
}

/// A device showing its pairing window, and where it can be reached.
#[derive(PartialEq, Debug)]
pub struct NearbyDevice {
    /// Its discovery ID.
    pub id: String,
    pub device: Nearby,
    /// What each sender said, the one heard first in front.
    pub addrs: Vec<Vec<PathAddr>>,
}

struct Discovery {
    core: Arc<Core>,
    mode: Mdns,
    port: u16,
    me: String,
    sockets: Vec<IfaceSocket>,
    /// For listing the interfaces.
    backoff: Backoff,
    known: BTreeMap<Source, Known>,
    ask_at: Instant,
    ask_gap: Duration,
    /// When the engine last got a new list of nearby devices.
    published_at: Option<Instant>,
    /// That list is out of date, and it is too soon for another.
    unpublished: bool,
}

enum Event {
    InterfacesChanged,
    ViewChanged,
    TimerDue,
    Packet(usize, io::Result<(usize, SocketAddr)>),
}

pub async fn run(core: Arc<Core>, mode: Mdns, port: u16) {
    let mut d = Discovery::new(core.clone(), mode, port);
    let mut view = core.watch();
    // One more byte shows that there was too much.
    let mut buf = [0; MAX_PACKET + 1];
    d.rescan(Instant::now());
    loop {
        let event = tokio::select! {
            biased;
            () = core.discovery.quit.wait() => break,
            () = core.discovery.rescan.notified() => Event::InterfacesChanged,
            Ok(()) = view.changed() => Event::ViewChanged,
            () = sleep_until(d.next()) => Event::TimerDue,
            (i, r) = next_packet(&d.sockets, &mut buf) => Event::Packet(i, r),
        };
        let now = Instant::now();
        match event {
            Event::InterfacesChanged => d.rescan(now),
            Event::ViewChanged => d.refresh_adverts(now),
            Event::TimerDue => d.on_time(now),
            Event::Packet(i, Ok((n, from))) => d.on_packet(i, &buf[..n], from, now),
            Event::Packet(i, Err(_)) => {
                d.sockets[i].io = None;
                d.sockets[i].failed(now);
            }
        }
        // One that works is enough.
        let refused = !d.sockets.is_empty() && d.sockets.iter().all(|sock| sock.refused);
        core.set_network_refused(refused);
    }
    d.say_goodbye();
    core.discovery.done.set();
}

/// The next packet on any interface that is not over its limit.
async fn next_packet(
    sockets: &[IfaceSocket],
    buf: &mut [u8],
) -> (usize, io::Result<(usize, SocketAddr)>) {
    let now = Instant::now();
    poll_fn(|cx| {
        for (i, sock) in sockets.iter().enumerate() {
            let Some(io) = sock
                .io
                .as_ref()
                .filter(|_| sock.paused_until().is_none_or(|t| t <= now))
            else {
                continue;
            };
            let mut b = ReadBuf::new(buf);
            if let Poll::Ready(r) = io.poll_recv_from(cx, &mut b) {
                return Poll::Ready((i, r.map(|from| (b.filled().len(), from))));
            }
        }
        Poll::Pending
    })
    .await
}

impl Discovery {
    fn new(core: Arc<Core>, mode: Mdns, port: u16) -> Self {
        let now = Instant::now();
        Self {
            me: core.discovery_id(),
            core,
            mode,
            port,
            sockets: Vec::new(),
            backoff: Backoff::default(),
            known: BTreeMap::new(),
            ask_at: now,
            ask_gap: SECOND,
            published_at: None,
            unpublished: false,
        }
    }

    /// The network may be another one now, so what was heard has to be
    /// confirmed.
    fn rescan(&mut self, now: Instant) {
        let soon = now + CONFIRM;
        for k in self.known.values_mut() {
            k.until = soon.min(k.until);
            if let Some((.., until)) = &mut k.shown {
                *until = soon.min(*until);
            }
        }
        self.backoff = Backoff::default();
        self.open_sockets(if_addrs::get_if_addrs(), now);
    }

    /// Begins again on the interfaces there are now. Also after waking, as a
    /// membership may not have survived that.
    fn open_sockets(&mut self, all: io::Result<Vec<Interface>>, now: Instant) {
        // What we have may still work.
        let Ok(all) = all else {
            return self.backoff.failed(now);
        };
        self.sockets.clear();
        for iface in choose(self.mode, &all) {
            let mut sock = IfaceSocket {
                advert: self.core.advert(&iface),
                iface,
                port: self.port,
                io: None,
                backoff: Backoff::default(),
                refused: false,
                announce_at: None,
                announced_at: None,
                traffic: Traffic::new(now),
            };
            sock.open(now);
            self.sockets.push(sock);
        }
        (self.ask_at, self.ask_gap) = (soon(now), SECOND);
    }

    fn refresh_adverts(&mut self, now: Instant) {
        for sock in &mut self.sockets {
            let new = self.core.advert(&sock.iface);
            if sock.advert != new {
                sock.advert = new;
                sock.announce(2, now);
            }
        }
    }

    fn next(&self) -> Instant {
        let shown = |k: &Known| k.shown.as_ref().map(|(.., until)| *until);
        let known = self
            .known
            .values()
            .flat_map(|k| [Some(k.until), shown(k)])
            .flatten();
        let publish = self
            .published_at
            .filter(|_| self.unpublished)
            .map(|t| t + PUBLISH_EVERY);
        let own = [self.backoff.retry_at, publish, Some(self.ask_at)]
            .into_iter()
            .flatten();
        let all = self
            .sockets
            .iter()
            .flat_map(IfaceSocket::next)
            .chain(known)
            .chain(own);
        all.min().expect("one at least")
    }

    fn on_time(&mut self, now: Instant) {
        if self.backoff.is_due(now) {
            self.open_sockets(if_addrs::get_if_addrs(), now);
        }
        for sock in &mut self.sockets {
            sock.on_time(now);
        }
        if self.ask_at <= now {
            for sock in &mut self.sockets {
                sock.send(question(), now);
            }
            self.ask_at = now + self.ask_gap;
            self.ask_gap = (self.ask_gap * 2).min(ASK_EVERY);
        }
        for k in self.known.values_mut() {
            k.shown.take_if(|(.., until)| *until <= now);
        }
        let old = self.known.iter().filter(|(_, k)| k.until <= now);
        for s in old.map(|(s, _)| s.clone()).collect::<Vec<_>>() {
            self.forget(&s);
        }
        self.publish_nearby(now);
    }

    fn on_packet(&mut self, i: usize, packet: &[u8], from: SocketAddr, now: Instant) {
        let sock = &mut self.sockets[i];
        if now >= sock.traffic.since + SECOND {
            sock.traffic = Traffic::new(now);
        }
        sock.traffic.read += 1;
        let SocketAddr::V4(from) = from else { return };
        // Anything from beyond this network was sent to us alone, by somebody
        // who should not have to be believed.
        if !sock.iface.has(*from.ip())
            || !is_about_us(packet, &self.me)
            || !sock.traffic.admit(*from.ip())
        {
            return;
        }
        match parse(packet, &sock.advert, &sock.iface) {
            Some(Message::Question(true)) => sock.announce(1, now),
            Some(Message::Answer(all)) if from.port() == self.port && !all.is_empty() => {
                let iface = sock.iface.index;
                let paired = self.core.discovery_ids();
                for s in all {
                    self.learn(iface, *from.ip(), s, &paired, now);
                }
                self.publish_nearby(now);
            }
            _ => {}
        }
    }

    fn say_goodbye(&mut self) {
        let now = Instant::now();
        for sock in self
            .sockets
            .iter_mut()
            .filter(|sock| sock.announced_at.is_some() && !sock.advert.ips.is_empty())
        {
            // Without it they forget us before long anyway. The name may have
            // been taken back since.
            let bye = Advert {
                shown: None,
                ..sock.advert.clone()
            };
            sock.send(bye.packet(0), now);
        }
    }
}
