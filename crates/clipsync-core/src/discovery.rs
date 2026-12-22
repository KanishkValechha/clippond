//! Finds other devices on the local network, and lets them find this one, with
//! multicast DNS (RFC 6762 and 6763).
//!
//! Only IPv4, as every LAN has that, and paired devices tell each other their
//! other addresses. Everything heard is hostile until TLS or a pairing says
//! otherwise, so what is kept has a limit and a time that nobody else can
//! choose. What each sender address says is kept apart, though such an address can
//! be forged.

use crate::{
    api::Nearby,
    engine::{Core, Mdns},
    link::Latch,
    net::{self, PathAddr, PathClass},
    wire,
};
use if_addrs::{IfAddr, Interface};
use simple_dns::{
    CLASS, Label, Name, Packet, PacketFlag, QTYPE, Question, ResourceRecord, TYPE,
    rdata::{PTR, RData, SRV, TXT},
};
use socket2::{Domain, Protocol, SockRef, Socket, Type};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    future::poll_fn,
    io,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    sync::Arc,
    task::Poll,
    time::Duration,
};
use tokio::{
    io::ReadBuf,
    net::UdpSocket,
    sync::Notify,
    time::{Instant, sleep_until},
};

pub const PORT: u16 = 5353;
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const SERVICE: [&str; 3] = ["_clipsync", "_tcp", "local"];
/// Of the protocol, as in the ALPN.
const VERSION: &[u8] = b"1";
/// For the caches of others, in seconds. We go by our own times below.
const TTL: u32 = 120;
/// No host name has a slash, so nothing the user types can mean a key.
pub const KEY: &str = "nearby/";

/// What fits an Ethernet frame. Reading names that point to names takes time
/// that grows with the square of the size.
const MAX_PACKET: usize = 1500;
const MAX_RECORDS: usize = 128;
/// From one sender about one device.
pub const MAX_ADDRS: usize = 2;
/// Senders to believe about one device. It has one for each interface.
const MAX_SENDERS: usize = 4;
/// Unpaired devices to remember, in all and from one sender.
const MAX_STRANGERS: usize = 64;
const MAX_FROM_ONE: usize = 16;
/// Packets a second on one interface: those read, those about us that are
/// looked into, and how many of these may come from one sender. The system
/// drops what is not read, which costs us nothing.
const MAX_READ: u32 = 1000;
const MAX_PARSED: u32 = 200;
const MAX_PARSED_FROM_ONE: u32 = 20;

const SECOND: Duration = Duration::from_secs(1);
/// How often to ask who is there. The engine forgets addresses after ten
/// minutes, so one lost answer does no harm.
const ASK_EVERY: Duration = Duration::from_secs(240);
const ADDRS_FOR: Duration = Duration::from_secs(600);
/// The same while somebody shows a pairing window, which can close or crash.
const ASK_NEARBY: Duration = Duration::from_secs(40);
const NEARBY_FOR: Duration = Duration::from_secs(100);
/// Every change is drawn, so a liar must not make many.
const TELL_EVERY: Duration = Duration::from_millis(500);
/// Whoever is still here after a change of network says so within this time.
const CONFIRM: Duration = Duration::from_secs(5);
/// Doubles with every failure, up to [`ASK_EVERY`].
const RETRY: Duration = Duration::from_secs(30);
const REFUSED_RETRY: Duration = Duration::from_secs(5);

/// How the engine reaches the task.
pub(crate) struct Signals {
    /// The interfaces may have changed.
    pub look: Notify,
    pub quit: Latch,
    /// It has said goodbye, or never ran.
    pub over: Latch,
}

impl Signals {
    pub fn new() -> Self {
        Self {
            look: Notify::new(),
            quit: Latch::new(),
            over: Latch::new(),
        }
    }
}

/// A device showing its pairing window, and where it can be reached.
#[derive(PartialEq, Debug)]
pub struct Near {
    /// Its discovery ID.
    pub id: String,
    pub device: Nearby,
    /// What each sender said, the one heard first in front.
    pub addrs: Vec<Vec<PathAddr>>,
}

/// What we say about ourselves on one interface.
#[derive(Clone, PartialEq, Debug)]
pub struct Advert {
    /// Random, and the host name as well. The real one would name the owner.
    pub id: String,
    pub port: u16,
    pub ips: Vec<Ipv4Addr>,
    /// Name and platform, only while the pairing window is open.
    pub shown: Option<(String, String)>,
}

fn name<'a>(labels: &[&'a str]) -> Name<'a> {
    let labels: Vec<_> = labels
        .iter()
        .map(|l| Label::new_unchecked(l.as_bytes()))
        .collect();
    Name::new_with_labels(&labels)
}

fn instance(id: &str) -> Name<'_> {
    name(&[id, SERVICE[0], SERVICE[1], SERVICE[2]])
}

fn host(id: &str) -> Name<'_> {
    name(&[id, SERVICE[2]])
}

impl Advert {
    fn records(&self, ttl: u32) -> simple_dns::Result<Vec<ResourceRecord<'static>>> {
        // With no address there is nothing to say.
        if self.ips.is_empty() {
            return Ok(Vec::new());
        }
        let (instance, host) = (instance(&self.id).into_owned(), host(&self.id).into_owned());
        let mut txt = TXT::new().with_attribute("v", Some(VERSION))?;
        if let Some((name, platform)) = &self.shown {
            txt.add_attribute("n", Some(name.as_bytes()))?;
            txt.add_attribute("p", Some(platform.as_bytes()))?;
        }
        let srv = SRV {
            priority: 0,
            weight: 0,
            port: self.port,
            target: host.clone(),
        };
        let record = |name: &Name<'static>, data: RData<'static>| {
            // Only this device has these, so they replace what it said before.
            let ours = !matches!(data, RData::PTR(_));
            ResourceRecord::new(name.clone(), CLASS::IN, ttl, data).with_cache_flush(ours)
        };
        let mut all = vec![
            record(&name(&SERVICE), RData::PTR(PTR(instance.clone()))),
            record(&instance, RData::SRV(srv)),
            record(&instance, RData::TXT(txt.into_owned())),
        ];
        all.extend(
            self.ips
                .iter()
                .map(|ip| record(&host, RData::A((*ip).into()))),
        );
        Ok(all)
    }

    /// Everything at once, so that nobody has to ask twice. With a `ttl` of 0
    /// it is a goodbye.
    fn packet(&self, ttl: u32) -> simple_dns::Result<Vec<u8>> {
        let mut p = Packet::new_reply(0);
        p.set_flags(PacketFlag::AUTHORITATIVE_ANSWER);
        p.answers = self.records(ttl)?;
        p.build_bytes_vec_compressed()
    }

    /// Whether `p` asks for a record of ours that it doesn't already have.
    fn is_wanted_by(&self, p: &Packet) -> bool {
        let known = |r: &ResourceRecord| p.answers.iter().any(|k| k == r && k.ttl >= r.ttl / 2);
        self.records(TTL).unwrap_or_default().iter().any(|r| {
            let asks = |q: &Question| {
                q.qname == r.name && r.match_qtype(q.qtype) && r.match_qclass(q.qclass)
            };
            p.questions.iter().any(asks) && !known(r)
        })
    }
}

fn question() -> simple_dns::Result<Vec<u8>> {
    let mut p = Packet::new_query(0);
    let kind = QTYPE::TYPE(TYPE::PTR);
    p.questions
        .push(Question::new(name(&SERVICE), kind, CLASS::IN.into(), false));
    p.build_bytes_vec()
}

/// What matters to us in a packet.
#[derive(Debug)]
enum Heard {
    /// Whether to answer.
    Question(bool),
    Answer(Vec<Said>),
}

#[derive(Debug)]
struct Said {
    id: String,
    /// Empty when it leaves.
    addrs: Vec<PathAddr>,
    shown: Option<(String, String)>,
}

/// Nearly everything that goes round is about somebody else.
fn is_about_us(packet: &[u8], me: &str) -> bool {
    let mentions = |s: &str| {
        packet
            .windows(s.len())
            .any(|w| w.eq_ignore_ascii_case(s.as_bytes()))
    };
    mentions(SERVICE[0]) || mentions(me)
}

/// `spot` is where it was heard, as only addresses there are believed.
fn read(packet: &[u8], me: &Advert, spot: &Spot) -> Option<Heard> {
    if packet.len() > MAX_PACKET {
        return None;
    }
    let counts = packet
        .get(4..12)?
        .chunks(2)
        .map(|c| usize::from(c[0]) << 8 | usize::from(c[1]));
    if counts.sum::<usize>() > MAX_RECORDS {
        return None;
    }
    let p = Packet::parse(packet).ok()?;
    if !p.has_flags(PacketFlag::RESPONSE) {
        return Some(Heard::Question(me.is_wanted_by(&p)));
    }
    let service = name(&SERVICE);
    let mut said: Vec<Said> = Vec::new();
    let all = || p.answers.iter().chain(&p.additional_records);
    for r in all() {
        let (whose, srv) = match &r.rdata {
            RData::SRV(s) => (&r.name, Some(s).filter(|s| r.ttl > 0 && s.port > 0)),
            RData::PTR(PTR(to)) if r.ttl == 0 && r.name == service => (to, None),
            _ => continue,
        };
        let Some(id) = id_of(whose, &service) else {
            continue;
        };
        if id.eq_ignore_ascii_case(&me.id)
            || said.len() == MAX_FROM_ONE
            || said.iter().any(|s| s.id == id)
        {
            continue;
        }
        let Some(srv) = srv else {
            said.push(Said {
                id,
                addrs: Vec::new(),
                shown: None,
            });
            continue;
        };
        let addr = |a: &ResourceRecord| match &a.rdata {
            RData::A(ip) if a.ttl > 0 && a.name == srv.target => {
                let ip = Ipv4Addr::from(ip.address);
                spot.has(ip).then(|| PathAddr::lan((ip, srv.port).into()))
            }
            _ => None,
        };
        let addrs: Vec<_> = all().filter_map(addr).take(MAX_ADDRS).collect();
        if addrs.is_empty() {
            continue;
        }
        let txt = all().find_map(|t| match &t.rdata {
            RData::TXT(data) if t.name == *whose => Some(data),
            _ => None,
        });
        let text = |key: &str| {
            let (_, value) = txt?
                .iter_raw()
                .find(|(k, _)| k.eq_ignore_ascii_case(key.as_bytes()))?;
            std::str::from_utf8(value?).ok().map(wire::clean_name)
        };
        let shown = text("n").map(|name| (name, text("p").unwrap_or_default()));
        said.push(Said { id, addrs, shown });
    }
    Some(Heard::Answer(said))
}

/// Ours have letters and digits only.
fn id_of(instance: &Name, service: &Name) -> Option<String> {
    let id = instance.without(service)?;
    let [label] = id.get_labels() else {
        return None;
    };
    let id = std::str::from_utf8(label.as_ref()).ok()?;
    let fine = !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    fine.then(|| id.to_string())
}

/// An interface to use.
#[derive(Clone, PartialEq, Debug)]
pub struct Spot {
    index: u32,
    pub ip: Ipv4Addr,
    mask: Ipv4Addr,
}

impl Spot {
    /// Whether an address belongs to the network there.
    pub fn has(&self, ip: Ipv4Addr) -> bool {
        let network = |a: Ipv4Addr| u32::from(a) & u32::from(self.mask);
        network(ip) == network(self.ip)
    }
}

fn choose(mode: Mdns, all: &[Interface]) -> Vec<Spot> {
    let fits = |i: &&Interface| match mode {
        Mdns::Off => false,
        Mdns::On => net::classify(&i.name, i.ip()) == Some(PathClass::Lan),
        Mdns::LoopbackOnly => i.is_loopback(),
    };
    let mut spots = BTreeMap::new();
    for i in all.iter().filter(fits) {
        if let (IfAddr::V4(a), Some(index)) = (&i.addr, i.index) {
            spots.entry(index).or_insert(Spot {
                index,
                ip: a.ip,
                mask: a.netmask,
            });
        }
    }
    spots.into_values().collect()
}

/// Sends and hears on this one interface only.
fn open(spot: &Spot, port: u16) -> io::Result<UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_nonblocking(true)?;
    // The system's own mDNS service and every browser listen there too.
    s.set_reuse_address(true)?;
    #[cfg(unix)]
    s.set_reuse_port(true)?;
    #[cfg(target_vendor = "apple")]
    s.bind_device_by_index_v4(std::num::NonZeroU32::new(spot.index))?;
    // Or it would hear what any other program has joined.
    #[cfg(target_os = "linux")]
    s.set_multicast_all_v4(false)?;
    // After a flood, old noise must not keep us from hearing anything new.
    s.set_recv_buffer_size(1 << 16)?;
    s.set_multicast_if_v4(&spot.ip)?;
    s.set_multicast_ttl_v4(255)?;
    s.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port).into())?;
    s.join_multicast_v4(&GROUP, &spot.ip)?;
    UdpSocket::from_std(s.into())
}

/// Something that failed, and when to try again.
#[derive(Default)]
struct Trouble {
    times: u32,
    retry_at: Option<Instant>,
}

impl Trouble {
    /// The user may allow it at any moment, and is waiting then.
    fn refused(&mut self, now: Instant) {
        self.retry_at.get_or_insert(now + REFUSED_RETRY);
    }
    fn add(&mut self, now: Instant) {
        if self.retry_at.is_none() {
            self.retry_at = Some(now + (RETRY * (1 << self.times.min(8))).min(ASK_EVERY));
            self.times += 1;
        }
    }
    fn is_due(&mut self, now: Instant) -> bool {
        self.retry_at.take_if(|t| *t <= now).is_some()
    }
}

/// What was heard on one interface in the current second.
struct Traffic {
    since: Instant,
    read: u32,
    parsed: u32,
    /// No longer than `parsed`.
    by: HashMap<Ipv4Addr, u32>,
}

impl Traffic {
    fn new(since: Instant) -> Self {
        Self {
            since,
            read: 0,
            parsed: 0,
            by: HashMap::new(),
        }
    }
    /// Whether to look into one more from there.
    fn has_room(&mut self, from: Ipv4Addr) -> bool {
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

struct Place {
    spot: Spot,
    port: u16,
    io: Option<UdpSocket>,
    trouble: Trouble,
    /// The system doesn't let us send here.
    refused: bool,
    advert: Advert,
    /// When to say it, and how many times.
    say: Option<(Instant, u32)>,
    said: Option<Instant>,
    traffic: Traffic,
}

impl Place {
    fn open(&mut self, now: Instant) {
        self.io = open(&self.spot, self.port).ok();
        if self.io.is_some() {
            self.say(2, now);
        } else {
            self.failed(now);
        }
    }

    /// For any reason but a refusal.
    fn failed(&mut self, now: Instant) {
        self.refused = false;
        self.trouble.add(now);
    }

    /// At most once a second, however many ask. Everybody hears the answer.
    fn say(&mut self, times: u32, now: Instant) {
        let at = self.said.map_or(now, |t| t + SECOND).max(soon(now));
        let (before, left) = self.say.unwrap_or((at, 0));
        self.say = Some((at.min(before), left.max(times)));
    }

    /// Reads nothing more until then.
    fn deaf_until(&self) -> Option<Instant> {
        (self.traffic.read >= MAX_READ).then(|| self.traffic.since + SECOND)
    }

    fn send(&mut self, packet: simple_dns::Result<Vec<u8>>, now: Instant) {
        let (Some(io), Ok(packet)) = (&self.io, packet) else {
            return;
        };
        let to = SocketAddrV4::new(GROUP, self.port).into();
        match SockRef::from(io).send_to(&packet, &to) {
            Ok(_) => (self.trouble, self.refused) = (Trouble::default(), false),
            Err(e) => self.not_sent(&e, now),
        }
    }

    fn not_sent(&mut self, e: &io::Error, now: Instant) {
        match e.kind() {
            // Busy. It is said again anyway.
            io::ErrorKind::WouldBlock => {}
            // A group is never out of reach on an interface that works. This is
            // what macOS says until the user has allowed the local network, and
            // the first time even before it has asked.
            io::ErrorKind::HostUnreachable => {
                self.refused = true;
                self.trouble.refused(now);
            }
            _ => self.failed(now),
        }
    }

    fn on_time(&mut self, now: Instant) {
        if self.trouble.is_due(now) {
            self.open(now);
        }
        if self.deaf_until().is_some_and(|t| t <= now) {
            self.traffic = Traffic::new(now);
        }
        if let Some((_, left)) = self.say.take_if(|(at, _)| *at <= now) {
            self.said = Some(now);
            if !self.advert.ips.is_empty() {
                self.send(self.advert.packet(TTL), now);
            }
            if left > 1 {
                self.say(left - 1, now);
            }
        }
    }

    fn next(&self) -> impl Iterator<Item = Instant> {
        let say = self.say.map(|(at, _)| at);
        [say, self.deaf_until(), self.trouble.retry_at]
            .into_iter()
            .flatten()
    }
}

/// A little later, so that not everybody answers at the same moment.
fn soon(now: Instant) -> Instant {
    let n = getrandom::u32().unwrap_or_default() % 100;
    now + Duration::from_millis(20 + u64::from(n))
}

/// Who said something about which device, and on which interface. Changing
/// what another said takes a forged sender address.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Source {
    id: String,
    place: u32,
    from: Ipv4Addr,
}

struct Known {
    since: Instant,
    heard: Instant,
    addrs: Vec<PathAddr>,
    until: Instant,
    shown: Option<(String, String, Instant)>,
}

/// The one heard longest ago, of those that share the most crowded group.
fn least_missed<'a, G: Ord>(
    all: impl Iterator<Item = (&'a Source, &'a Known)> + Clone,
    group: impl Fn(&Source) -> G,
) -> Option<Source> {
    let mut sizes = BTreeMap::new();
    for (s, _) in all.clone() {
        *sizes.entry(group(s)).or_insert(0) += 1;
    }
    all.min_by_key(|(s, k)| (Reverse(sizes[&group(s)]), k.heard))
        .map(|(s, _)| s.clone())
}

struct Discovery {
    core: Arc<Core>,
    mode: Mdns,
    port: u16,
    me: String,
    places: Vec<Place>,
    /// With listing the interfaces.
    trouble: Trouble,
    known: BTreeMap<Source, Known>,
    ask_at: Instant,
    ask_gap: Duration,
    /// When the nearby list last changed, and whether it is behind.
    told: Option<Instant>,
    untold: bool,
}

enum Event {
    Look,
    View,
    Time,
    Heard(usize, io::Result<(usize, SocketAddr)>),
}

pub async fn run(core: Arc<Core>, mode: Mdns, port: u16) {
    let mut d = Discovery::new(core.clone(), mode, port);
    let mut view = core.watch();
    // One more byte shows that there was too much.
    let mut buf = [0; MAX_PACKET + 1];
    d.look_around(Instant::now());
    loop {
        let event = tokio::select! {
            biased;
            () = core.discovery.quit.wait() => break,
            () = core.discovery.look.notified() => Event::Look,
            Ok(()) = view.changed() => Event::View,
            () = sleep_until(d.next()) => Event::Time,
            (i, r) = hear(&d.places, &mut buf) => Event::Heard(i, r),
        };
        let now = Instant::now();
        match event {
            Event::Look => d.look_around(now),
            Event::View => d.look_at_ourselves(now),
            Event::Time => d.on_time(now),
            Event::Heard(i, Ok((n, from))) => d.hear(i, &buf[..n], from, now),
            Event::Heard(i, Err(_)) => {
                d.places[i].io = None;
                d.places[i].failed(now);
            }
        }
        // One that works is enough.
        let refused = !d.places.is_empty() && d.places.iter().all(|p| p.refused);
        core.set_network_refused(refused);
    }
    d.say_goodbye();
    core.discovery.over.set();
}

/// The next packet on any interface that is not over its limit.
async fn hear(places: &[Place], buf: &mut [u8]) -> (usize, io::Result<(usize, SocketAddr)>) {
    let now = Instant::now();
    poll_fn(|cx| {
        for (i, p) in places.iter().enumerate() {
            let Some(io) =
                p.io.as_ref()
                    .filter(|_| p.deaf_until().is_none_or(|t| t <= now))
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
            places: Vec::new(),
            trouble: Trouble::default(),
            known: BTreeMap::new(),
            ask_at: now,
            ask_gap: SECOND,
            told: None,
            untold: false,
        }
    }

    /// The network may be another one now, so what was heard has to be
    /// confirmed.
    fn look_around(&mut self, now: Instant) {
        let soon = now + CONFIRM;
        for k in self.known.values_mut() {
            k.until = soon.min(k.until);
            if let Some((.., until)) = &mut k.shown {
                *until = soon.min(*until);
            }
        }
        self.trouble = Trouble::default();
        self.open_all(if_addrs::get_if_addrs(), now);
    }

    /// Begins again on the interfaces there are now. Also after waking, as a
    /// membership may not have survived that.
    fn open_all(&mut self, all: io::Result<Vec<Interface>>, now: Instant) {
        // What we have may still work.
        let Ok(all) = all else {
            return self.trouble.add(now);
        };
        self.places.clear();
        for spot in choose(self.mode, &all) {
            let mut p = Place {
                advert: self.core.advert(&spot),
                spot,
                port: self.port,
                io: None,
                trouble: Trouble::default(),
                refused: false,
                say: None,
                said: None,
                traffic: Traffic::new(now),
            };
            p.open(now);
            self.places.push(p);
        }
        (self.ask_at, self.ask_gap) = (soon(now), SECOND);
    }

    fn look_at_ourselves(&mut self, now: Instant) {
        for p in &mut self.places {
            let new = self.core.advert(&p.spot);
            if p.advert != new {
                p.advert = new;
                p.say(2, now);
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
        let tell = self.told.filter(|_| self.untold).map(|t| t + TELL_EVERY);
        let own = [self.trouble.retry_at, tell, Some(self.ask_at)]
            .into_iter()
            .flatten();
        let all = self
            .places
            .iter()
            .flat_map(Place::next)
            .chain(known)
            .chain(own);
        all.min().expect("one at least")
    }

    fn on_time(&mut self, now: Instant) {
        if self.trouble.is_due(now) {
            self.open_all(if_addrs::get_if_addrs(), now);
        }
        for p in &mut self.places {
            p.on_time(now);
        }
        if self.ask_at <= now {
            for p in &mut self.places {
                p.send(question(), now);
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
        self.tell(now);
    }

    fn hear(&mut self, i: usize, packet: &[u8], from: SocketAddr, now: Instant) {
        let p = &mut self.places[i];
        if now >= p.traffic.since + SECOND {
            p.traffic = Traffic::new(now);
        }
        p.traffic.read += 1;
        let SocketAddr::V4(from) = from else { return };
        // Anything from beyond this network was sent to us alone, by somebody
        // who should not have to be believed.
        if !p.spot.has(*from.ip())
            || !is_about_us(packet, &self.me)
            || !p.traffic.has_room(*from.ip())
        {
            return;
        }
        match read(packet, &p.advert, &p.spot) {
            Some(Heard::Question(true)) => p.say(1, now),
            Some(Heard::Answer(all)) if from.port() == self.port && !all.is_empty() => {
                let place = p.spot.index;
                let paired = self.core.discovery_ids();
                for s in all {
                    self.learn(place, *from.ip(), s, &paired, now);
                }
                self.tell(now);
            }
            _ => {}
        }
    }

    fn learn(
        &mut self,
        place: u32,
        from: Ipv4Addr,
        s: Said,
        paired: &HashSet<String>,
        now: Instant,
    ) {
        let source = Source {
            id: s.id,
            place,
            from,
        };
        if s.addrs.is_empty() {
            return self.forget(&source);
        }
        if !self.known.contains_key(&source) {
            self.make_room(&source, paired);
        }
        let since = self.known.get(&source).map_or(now, |k| k.since);
        let shown = s
            .shown
            .map(|(name, platform)| (name, platform, now + NEARBY_FOR));
        let k = Known {
            since,
            heard: now,
            addrs: s.addrs,
            until: now + ADDRS_FOR,
            shown,
        };
        self.known.insert(source.clone(), k);
        self.pass_on(&source.id);
    }

    fn forget(&mut self, s: &Source) {
        if self.known.remove(s).is_some() {
            self.pass_on(&s.id);
        }
    }

    fn pass_on(&self, id: &str) {
        let of = self.known.iter().filter(|(s, _)| s.id == id);
        self.core
            .discovered(id, of.flat_map(|(_, k)| &k.addrs).copied().collect());
    }

    /// Whoever says the most loses something first, so that a liar pushes out
    /// its own lies.
    fn make_room(&mut self, new: &Source, paired: &HashSet<String>) {
        let same = self.known.iter().filter(|(s, _)| s.id == new.id);
        let strangers = self.known.iter().filter(|(s, _)| !paired.contains(&s.id));
        let own = strangers.clone().filter(|(s, _)| s.from == new.from);
        let out = if same.clone().count() >= MAX_SENDERS {
            least_missed(same, |s| s.place)
        } else if paired.contains(&new.id) {
            None
        } else if own.clone().count() >= MAX_FROM_ONE {
            least_missed(own, |_| ())
        } else if strangers.clone().count() >= MAX_STRANGERS {
            least_missed(strangers, |s| s.from)
        } else {
            None
        };
        if let Some(s) = out {
            self.forget(&s);
        }
    }

    /// Passes on who shows a pairing window.
    fn tell(&mut self, now: Instant) {
        self.untold = self.told.is_some_and(|t| now < t + TELL_EVERY);
        if self.untold {
            return;
        }
        let mut all: Vec<_> = self
            .known
            .iter()
            .filter(|(_, k)| k.shown.is_some())
            .collect();
        // Whoever was here first keeps its name and its place in the list.
        all.sort_by_key(|(_, k)| k.since);
        let mut near: Vec<Near> = Vec::new();
        for (s, k) in all {
            let Some((name, platform, _)) = k.shown.clone() else {
                continue;
            };
            if let Some(n) = near.iter_mut().find(|n| n.id == s.id) {
                n.addrs.push(k.addrs.clone());
                continue;
            }
            let device = Nearby {
                key: format!("{KEY}{}", s.id),
                name,
                platform,
            };
            near.push(Near {
                id: s.id.clone(),
                device,
                addrs: vec![k.addrs.clone()],
            });
        }
        if !near.is_empty() {
            self.ask_at = self.ask_at.min(now + ASK_NEARBY);
        }
        if self.core.set_nearby(near) {
            self.told = Some(now);
        }
    }

    fn say_goodbye(&mut self) {
        let now = Instant::now();
        for p in self
            .places
            .iter_mut()
            .filter(|p| p.said.is_some() && !p.advert.ips.is_empty())
        {
            // Without it they forget us before long anyway. The name may have
            // been taken back since.
            let bye = Advert {
                shown: None,
                ..p.advert.clone()
            };
            p.send(bye.packet(0), now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        api::{Command, PairingAttempt},
        engine::tests as lab,
        testing::MemNet,
    };
    use if_addrs::{Ifv4Addr, Ifv6Addr};
    use simple_dns::QCLASS;
    use std::{net::IpAddr, os::fd::AsRawFd};

    fn interface(name: &str, index: u32, ip: &str) -> Interface {
        let addr = match ip.parse().unwrap() {
            IpAddr::V4(ip) => {
                let netmask = Ipv4Addr::new(255, 255, 255, 0);
                IfAddr::V4(Ifv4Addr {
                    ip,
                    netmask,
                    prefixlen: 24,
                    broadcast: None,
                })
            }
            IpAddr::V6(ip) => {
                let netmask = "ffff:ffff:ffff:ffff::".parse().unwrap();
                IfAddr::V6(Ifv6Addr {
                    ip,
                    netmask,
                    prefixlen: 64,
                    broadcast: None,
                })
            }
        };
        Interface {
            name: name.into(),
            addr,
            index: Some(index),
        }
    }

    #[test]
    fn only_the_right_interfaces_are_used() {
        let all = [
            interface("lo0", 1, "127.0.0.1"),
            interface("lo0", 1, "::1"),
            interface("en0", 4, "2001:db8::5"),
            interface("en0", 4, "192.168.1.5"),
            interface("en0", 4, "fe80::5"),
            interface("en5", 7, "169.254.8.8"),
            interface("en6", 8, "2001:db8::6"),
            interface("utun3", 9, "10.8.0.2"),
            interface("tailscale0", 10, "100.90.1.1"),
        ];
        let of = |mode| -> Vec<(u32, String)> {
            choose(mode, &all)
                .into_iter()
                .map(|s| (s.index, s.ip.to_string()))
                .collect()
        };
        assert_eq!(of(Mdns::Off), []);
        assert_eq!(of(Mdns::LoopbackOnly), [(1, "127.0.0.1".into())]);
        assert_eq!(of(Mdns::On), [(4, "192.168.1.5".into())]);
    }

    const fn spot(index: u32, net: u8) -> Spot {
        let mask = Ipv4Addr::new(255, 255, 255, 0);
        Spot {
            index,
            ip: Ipv4Addr::new(10, 0, net, 1),
            mask,
        }
    }
    const HERE: Spot = spot(1, 0);

    /// From a device that others see at this address.
    fn advert_at(id: &str, ip: [u8; 4]) -> Advert {
        let shown = Some(("Zoë = 👍".into(), "macOS".into()));
        Advert {
            id: id.into(),
            port: 4321,
            ips: vec![ip.into()],
            shown,
        }
    }
    fn advert(id: &str) -> Advert {
        advert_at(id, [10, 0, 0, 2])
    }
    fn said(packet: &[u8]) -> Vec<Said> {
        match read(packet, &advert("me"), &HERE) {
            Some(Heard::Answer(s)) => s,
            _ => Vec::new(),
        }
    }
    fn is_answered(packet: &[u8]) -> bool {
        matches!(
            read(packet, &advert("me"), &HERE),
            Some(Heard::Question(true))
        )
    }

    #[test]
    fn an_advert_arrives_as_it_was_sent() {
        let a = advert("abc234");
        let s = said(&a.packet(TTL).unwrap()).remove(0);
        assert_eq!((&s.id, &s.shown), (&a.id, &a.shown));
        assert_eq!(s.addrs, ["10.0.0.2:4321".parse().unwrap()]);

        let bye = said(&a.packet(0).unwrap()).remove(0);
        assert_eq!(
            (bye.id, bye.addrs.len(), bye.shown),
            (a.id.clone(), 0, None)
        );
        // Our own come back to us, and somebody may copy them.
        assert!(said(&advert("ME").packet(TTL).unwrap()).is_empty());
        // The longest name there can be.
        let shown = Some(("👍".repeat(60), "👍".repeat(60)));
        assert!(Advert { shown, ..a }.packet(TTL).unwrap().len() <= MAX_PACKET);
    }

    /// Or a stranger could have us dial anybody on the internet.
    #[test]
    fn only_addresses_of_the_network_it_was_heard_on_are_believed() {
        let a = Advert {
            ips: vec![[8, 8, 8, 8].into(), [10, 0, 1, 2].into()],
            ..advert("abc")
        };
        assert!(said(&a.packet(TTL).unwrap()).is_empty());
        let mut ips = a.ips;
        ips.extend([[10, 0, 0, 7], [10, 0, 0, 8], [10, 0, 0, 9]].map(Ipv4Addr::from));
        let s = said(
            &Advert {
                ips,
                ..advert("abc")
            }
            .packet(TTL)
            .unwrap(),
        )
        .remove(0);
        let addrs: Vec<_> = s.addrs.iter().map(ToString::to_string).collect();
        assert_eq!(addrs, ["10.0.0.7:4321", "10.0.0.8:4321"]);
    }

    #[test]
    fn while_the_window_is_closed_the_records_say_nothing() {
        let packet = Advert {
            shown: None,
            ..advert("abc234")
        }
        .packet(TTL)
        .unwrap();
        let p = Packet::parse(&packet).unwrap();
        let mut all = Vec::new();
        for r in &p.answers {
            all.push(match &r.rdata {
                RData::PTR(to) => format!("{} PTR {}", r.name, to.0),
                RData::SRV(s) => format!("{} SRV {} {}", r.name, s.port, s.target),
                RData::TXT(t) => {
                    let text: Vec<_> = t.iter_raw().collect();
                    assert_eq!(text, [(&b"v"[..], Some(&b"1"[..]))]);
                    format!("{} TXT", r.name)
                }
                RData::A(_) => format!("{} address", r.name),
                other => panic!("{other:?}"),
            });
        }
        let service = "_clipsync._tcp.local";
        assert_eq!(
            all,
            [
                format!("{service} PTR abc234.{service}"),
                format!("abc234.{service} SRV 4321 abc234.local"),
                format!("abc234.{service} TXT"),
                "abc234.local address".into(),
            ]
        );
        assert!(p.additional_records.is_empty() && p.name_servers.is_empty());
    }

    #[test]
    fn a_question_is_answered_if_it_asks_for_something_new() {
        let ask = |about: &[(Name<'static>, QTYPE)], class: QCLASS, known: &[(usize, u32)]| {
            let mut p = Packet::new_query(0);
            for (n, kind) in about {
                p.questions
                    .push(Question::new(n.clone(), *kind, class, true));
            }
            // By their place in our own advert.
            for (i, ttl) in known {
                let mut r = advert("me").records(TTL).unwrap().remove(*i);
                r.ttl = *ttl;
                p.answers.push(r);
            }
            is_answered(&p.build_bytes_vec().unwrap())
        };
        let is = |t| QTYPE::TYPE(t);
        let internet = CLASS::IN.into();
        let one = |n, t| ask(&[(n, t)], internet, &[]);
        assert!(is_answered(&question().unwrap()));
        for t in [is(TYPE::PTR), QTYPE::ANY] {
            assert!(one(name(&SERVICE), t), "{t:?}");
        }
        for t in [is(TYPE::SRV), is(TYPE::TXT), QTYPE::ANY] {
            assert!(one(instance("me"), t), "{t:?}");
        }
        assert!(one(host("me"), is(TYPE::A)));
        // Another type, another class, somebody else.
        assert!(!one(name(&SERVICE), is(TYPE::TXT)) && !one(instance("me"), is(TYPE::A)));
        assert!(!one(host("me"), is(TYPE::AAAA)));
        assert!(!ask(&[(name(&SERVICE), QTYPE::ANY)], CLASS::CH.into(), &[]));
        assert!(!one(instance("you"), QTYPE::ANY) && !one(host("you"), QTYPE::ANY));

        // What it knows well enough need not be said, one by one.
        let ptr = (name(&SERVICE), is(TYPE::PTR));
        let srv = (instance("me"), is(TYPE::SRV));
        assert!(!ask(std::slice::from_ref(&ptr), internet, &[(0, TTL)]));
        assert!(ask(std::slice::from_ref(&ptr), internet, &[(0, TTL / 4)]));
        assert!(ask(std::slice::from_ref(&ptr), internet, &[(1, TTL)]));
        assert!(ask(&[ptr.clone(), srv.clone()], internet, &[(0, TTL)]));
        assert!(!ask(&[ptr, srv.clone()], internet, &[(0, TTL), (1, TTL)]));
        // It knows an old port.
        let mut p = Packet::new_query(0);
        p.questions
            .push(Question::new(srv.0, srv.1, internet, false));
        let old = Advert {
            port: 1,
            ..advert("me")
        };
        p.answers.push(old.records(TTL).unwrap().remove(1));
        assert!(is_answered(&p.build_bytes_vec().unwrap()));
    }

    /// Numbers that look random and are the same every time.
    fn numbers() -> impl FnMut(usize) -> usize {
        let mut x = 0x9e37_79b9_7f4a_7c15_u64;
        move |below| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 8) as usize % below
        }
    }

    #[test]
    fn no_packet_does_harm() {
        let mut n = numbers();
        let good = [advert("abc234").packet(TTL).unwrap(), question().unwrap()];
        let mut understood = 0;
        for i in 0..100_000 {
            let mut p = good[i % 2].clone();
            for _ in 0..1 + n(6) {
                let at = n(p.len());
                match n(4) {
                    0 => p.truncate(at.max(1)),
                    1 => p.insert(at, n(256) as u8),
                    // Where names point to other names.
                    2 => p[at] = 0xc0,
                    _ => p[at] = n(256) as u8,
                }
            }
            for s in said(&p) {
                understood += 1;
                assert!(s.id.len() <= 63 && !s.id.contains([':', '.', '/']));
                assert!(s.addrs.len() <= MAX_ADDRS);
                assert!(
                    s.shown
                        .is_none_or(|(n, p)| n.chars().count().max(p.len()) <= 240)
                );
            }
        }
        assert!(understood > 1000, "{understood}");

        // Names that point at each other, or at themselves.
        let mut p = good[0].clone();
        p[12] = 0xc0;
        p[13] = 12;
        said(&p);
        // Records without end, of the wrong kinds and for the wrong names.
        let (a, b) = (instance("a"), host("b"));
        let target = || {
            RData::SRV(SRV {
                priority: 0,
                weight: 0,
                port: 1,
                target: b.clone(),
            })
        };
        let many = |count: usize, make: &dyn Fn(usize) -> ResourceRecord<'static>| {
            let mut p = Packet::new_reply(0);
            p.answers.extend((0..count).map(make));
            let p = p.build_bytes_vec_compressed().unwrap();
            assert!(p.len() > 16 * count, "{}", p.len());
            p
        };
        let record = |name: Name<'_>, data: RData<'_>| {
            ResourceRecord::new(name.into_owned(), CLASS::IN, TTL, data.into_owned())
        };
        let ip = |i: usize| RData::A(Ipv4Addr::new(10, 0, 0, i as u8).into());
        let mixed = |i| match i {
            0 => record(a.clone(), target()),
            _ => record(b.clone(), ip(i)),
        };
        assert_eq!(said(&many(80, &mixed))[0].addrs.len(), MAX_ADDRS);
        let small = |_| {
            record(
                name(&["_clipsync"]),
                RData::NULL(0, simple_dns::rdata::NULL::new(&[]).unwrap()),
            )
        };
        let crowded = |n: usize| {
            let mut p = Packet::new_reply(0);
            p.answers.push(record(a.clone(), target()));
            p.answers.push(record(b.clone(), ip(3)));
            p.answers.extend((2..n).map(small));
            // Small enough, but for the number of records.
            p.build_bytes_vec_compressed().unwrap()
        };
        assert!(crowded(MAX_RECORDS).len() > MAX_PACKET || said(&crowded(MAX_RECORDS)).len() == 1);
        assert!(said(&crowded(MAX_RECORDS + 1)).is_empty());
        let ids: Vec<_> = (0..20).map(|i| format!("x{i}")).collect();
        let crowd = |i: usize| match i {
            0 => record(b.clone(), ip(3)),
            i => record(instance(&ids[i - 1]), target()),
        };
        assert_eq!(said(&many(20, &crowd)).len(), MAX_FROM_ONE);
        for odd in ["a:1", "10.0.0.1", "é", "a b", "a/b", ""] {
            let one = |i| match i {
                0 => record(b.clone(), ip(3)),
                _ => record(instance(odd), target()),
            };
            assert!(said(&many(2, &one)).is_empty(), "{odd}");
        }
    }

    /// Names that point to names that point to names, as many as fit.
    fn pointers(size: usize) -> Vec<u8> {
        let records = 60;
        let row = (size - 12 - 23 - records * 14) / 2;
        let mut p = vec![0, 0, 0x84, 0, 0, 0, 0, 1 + records as u8, 0, 0, 0, 0];
        // One of an unknown kind, which may hold anything.
        p.extend([0, 0, 10, 0, 1, 0, 0, 0, 9]);
        p.extend((12 + row as u16 * 2).to_be_bytes());
        let mut last = p.len() as u16;
        p.extend(b"\x09_clipsync\x00\x00");
        for _ in 0..row {
            let at = p.len() as u16;
            p.extend((0xc000 | last).to_be_bytes());
            last = at;
        }
        for _ in 0..records {
            p.extend((0xc000 | last).to_be_bytes());
            p.extend([0, 12, 0, 1, 0, 0, 0, 9, 0, 2]);
            p.extend((0xc000 | last).to_be_bytes());
        }
        assert!(p.len() <= size && is_about_us(&p, "me"));
        p
    }

    #[test]
    fn a_long_packet_is_not_even_read() {
        let mut p = advert("abc").packet(TTL).unwrap();
        p.resize(MAX_PACKET, 0);
        assert_eq!(said(&p).len(), 1);
        p.push(0);
        assert!(said(&p).is_empty());
        for size in [MAX_PACKET, 3999, 8999] {
            let p = pointers(size);
            let start = std::time::Instant::now();
            for _ in 0..20 {
                assert!(Packet::parse(&p).is_ok(), "it should be a valid one");
            }
            println!(
                "{size} bytes of pointers take {:?} to read",
                start.elapsed() / 20
            );
        }
        assert!(read(&pointers(8999), &advert("me"), &HERE).is_none());
    }

    /// With a port of its own, so that nothing else on this computer joins in.
    async fn lab() -> (tempfile::TempDir, crate::engine::Engine, Discovery) {
        let (dir, engine, _) = lab::alpha(&MemNet::default()).await;
        let free = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        let d = Discovery::new(lab::core(&engine), Mdns::LoopbackOnly, port);
        (dir, engine, d)
    }

    impl Discovery {
        /// Its socket is on the loopback interface, but it believes otherwise.
        fn pretend(&mut self, now: Instant) {
            self.look_around(now);
            self.places[0].spot = HERE;
        }
        /// Another interface, with no socket.
        fn second_place(&mut self, spot: Spot, now: Instant) {
            self.places.push(Place {
                spot,
                port: self.port,
                io: None,
                trouble: Trouble::default(),
                refused: false,
                advert: advert("me"),
                say: None,
                said: None,
                traffic: Traffic::new(now),
            });
        }
        fn gets(&mut self, a: &Advert, ttl: u32, from: [u8; 4], now: Instant) {
            let from = SocketAddr::from((from, self.port));
            let is_there = |p: &Place| matches!(from, SocketAddr::V4(f) if p.spot.has(*f.ip()));
            let place = self.places.iter().position(is_there).unwrap_or(0);
            self.hear(place, &a.packet(ttl).unwrap(), from, now);
        }
        fn addrs(&self, id: &str) -> Vec<String> {
            let of = self.known.iter().filter(|(s, _)| s.id == id);
            of.flat_map(|(_, k)| &k.addrs)
                .map(ToString::to_string)
                .collect()
        }
    }

    const LIAR: [u8; 4] = [10, 0, 0, 66];

    /// Asks the system rather than trusting what we meant to do.
    #[tokio::test]
    async fn loopback_only_touches_no_other_interface() {
        let (_dir, _engine, mut d) = lab().await;
        d.look_around(Instant::now());
        assert_eq!(d.places.len(), 1);
        let s = SockRef::from(d.places[0].io.as_ref().unwrap());
        let all = if_addrs::get_if_addrs().unwrap();
        let lo = all.iter().find(|i| i.ip() == Ipv4Addr::LOCALHOST).unwrap();
        // What it sends goes there.
        assert_eq!(s.multicast_if_v4().unwrap(), Ipv4Addr::LOCALHOST);
        #[cfg(target_vendor = "apple")]
        assert_eq!(s.device_index_v4().unwrap().map(u32::from), lo.index);
        // One can only leave what was joined.
        let mut others = 0;
        for i in all.iter().filter(|i| i.index != lo.index) {
            if let IpAddr::V4(ip) = i.ip() {
                assert!(
                    s.leave_multicast_v4(&GROUP, &ip).is_err(),
                    "{} was joined",
                    i.name
                );
                others += 1;
            }
        }
        s.leave_multicast_v4(&GROUP, &Ipv4Addr::LOCALHOST).unwrap();
        println!("not joined on {others} other addresses");
    }

    /// The engine there listens on every IPv4 address.
    #[tokio::test]
    async fn only_an_address_of_that_network_is_advertised() {
        let (_dir, engine, _) = lab().await;
        let a = lab::core(&engine).advert(&HERE);
        assert_eq!(
            (a.ips.as_slice(), a.port, a.shown),
            (&[HERE.ip][..], 1, None)
        );
        let addrs = [
            "8.8.8.8:5",
            "10.0.1.9:5",
            "10.0.0.9:6",
            "[2001:db8::1]:6",
            "10.0.0.8:7",
        ];
        let addrs = addrs.map(|a| a.parse().unwrap()).to_vec();
        let (_dir, engine, _) =
            lab::alpha_with(&MemNet::default(), |c| c.advertise = Some(addrs)).await;
        let a = lab::core(&engine).advert(&HERE);
        assert_eq!(
            (a.ips.as_slice(), a.port),
            (&[Ipv4Addr::new(10, 0, 0, 9)][..], 6)
        );
        assert!(lab::core(&engine).advert(&spot(1, 77)).ips.is_empty());
    }

    #[tokio::test]
    async fn a_port_that_is_taken_is_tried_again() {
        let (_dir, engine, mut d) = lab().await;
        let taken = std::net::UdpSocket::bind(("0.0.0.0", d.port)).unwrap();
        let now = Instant::now();
        d.look_around(now);
        assert!(d.places[0].io.is_none());
        assert_eq!(d.places[0].trouble.retry_at, Some(now + RETRY));
        assert!(engine.view().borrow().port.is_some());
        // Nothing is tried before that, and it waits longer if it fails again.
        let mut at = now;
        while at < now + RETRY {
            at = d.next();
            d.on_time(at);
        }
        assert!(d.places[0].io.is_none());
        assert_eq!(d.places[0].trouble.retry_at, Some(at + 2 * RETRY));
        drop(taken);
        d.on_time(at + 2 * RETRY);
        assert!(d.places[0].io.is_some() && d.places[0].trouble.retry_at.is_none());
    }

    /// What macOS does until the user allows the local network, as far as Apple
    /// and others describe it. It is never asked for here.
    #[tokio::test]
    async fn a_refusal_is_told_apart_from_other_trouble() {
        let (_dir, _engine, mut d) = lab().await;
        let now = Instant::now();
        d.look_around(now);
        let p = &mut d.places[0];
        for kind in [io::ErrorKind::WouldBlock, io::ErrorKind::NetworkDown] {
            p.not_sent(&kind.into(), now);
            assert!(!p.refused, "{kind:?}");
        }
        p.trouble = Trouble::default();
        // EHOSTUNREACH
        p.not_sent(&io::Error::from_raw_os_error(65), now);
        assert!(p.refused);
        // Soon, however often it has failed.
        assert_eq!(p.trouble.retry_at, Some(now + REFUSED_RETRY));
        p.send(question(), now);
        assert!(!p.refused && p.trouble.retry_at.is_none());

        // Whatever goes wrong next, it is no longer that.
        let refusal = || io::Error::from_raw_os_error(65);
        p.not_sent(&refusal(), now);
        p.not_sent(&io::ErrorKind::NetworkDown.into(), now);
        assert!(!p.refused);
        p.not_sent(&refusal(), now);
        p.io = None;
        let _taken = std::net::UdpSocket::bind(("0.0.0.0", p.port)).unwrap();
        p.open(now);
        assert!(p.io.is_none() && !p.refused);
    }

    #[tokio::test]
    async fn a_list_of_interfaces_that_fails_is_asked_for_again() {
        let (_dir, _engine, mut d) = lab().await;
        let now = Instant::now();
        d.open_all(Err(io::Error::other("no list")), now);
        assert!(d.places.is_empty());
        d.on_time(now + RETRY);
        assert!(d.places[0].io.is_some() && d.trouble.retry_at.is_none());
        // What works is kept if it fails later.
        d.open_all(Err(io::Error::other("no list")), now + RETRY);
        assert!(d.places[0].io.is_some() && d.trouble.retry_at.is_some());
    }

    #[tokio::test]
    async fn one_interface_that_fails_leaves_the_others_alone() {
        let (_dir, _engine, mut d) = lab().await;
        let start = Instant::now();
        d.look_around(start);
        // There is no such interface.
        d.second_place(spot(9999, 9), start);
        d.places[1].open(start);
        let socket = d.places[0].io.as_ref().unwrap().as_raw_fd();
        let (mut said, mut tries, mut last) = (0, 1, d.places[1].trouble.retry_at);
        let mut at = start;
        while at < start + Duration::from_secs(3600) {
            at = d.next();
            let before = d.places[0].said;
            d.on_time(at);
            said += usize::from(d.places[0].said != before);
            tries += usize::from(d.places[1].trouble.retry_at != last);
            last = d.places[1].trouble.retry_at;
        }
        println!("{tries} tries in an hour, and the other one spoke {said} times");
        assert!((10..=20).contains(&tries), "{tries}");
        assert_eq!(
            (said, d.places[0].io.as_ref().unwrap().as_raw_fd()),
            (2, socket)
        );
    }

    #[tokio::test]
    async fn an_idle_network_costs_next_to_nothing() {
        let (_dir, _engine, mut d) = lab().await;
        let start = Instant::now();
        d.look_around(start);
        let (mut at, mut woke) = (start, 0);
        while at < start + Duration::from_secs(3600) {
            let next = d.next();
            assert!(next > at || woke == 0, "it runs in circles");
            at = next;
            d.on_time(at);
            woke += 1;
        }
        println!("{woke} times in the first hour");
        assert!(woke <= 30, "{woke}");
    }

    #[tokio::test]
    async fn a_crowd_fills_no_memory_and_pushes_out_no_friend() {
        let (_dir, engine, mut d) = lab().await;
        let start = Instant::now();
        d.pretend(start);
        let mut n = 0;
        let mut gets = |d: &mut Discovery, a: &Advert, ttl, from: u8| {
            n += 1;
            let at = start + Duration::from_millis(60) * n;
            d.gets(a, ttl, [10, 0, 0, from], at);
            at
        };
        gets(&mut d, &advert("id-of-beta"), TTL, 2);
        gets(&mut d, &advert("good"), TTL, 3);
        // One sender with many names keeps to its own share.
        for i in 0..100 {
            gets(&mut d, &advert(&format!("x{i}")), TTL, 66);
        }
        assert_eq!(d.known.len(), MAX_FROM_ONE + 2);
        // So do five together, and more of them lose their own lies first.
        for i in 0..500 {
            gets(&mut d, &advert(&format!("y{i}")), TTL, 67 + i as u8 % 5);
        }
        assert_eq!(d.known.len(), MAX_STRANGERS + 1);
        assert_eq!((d.addrs("id-of-beta").len(), d.addrs("good").len()), (1, 1));

        // From elsewhere, from an ordinary program, or as if from us.
        let at = start + Duration::from_secs(50);
        d.gets(&advert("outside"), TTL, [10, 9, 9, 9], at);
        let program = SocketAddr::from(([10, 0, 0, 5], 60_000));
        d.hear(0, &advert("program").packet(TTL).unwrap(), program, at);
        let copy = advert(&d.me);
        d.gets(&copy, TTL, LIAR, at);
        let me = d.me.clone();
        assert!(
            ["outside", "program", &me]
                .iter()
                .all(|i| d.addrs(i).is_empty())
        );

        // The list leaves out those who are paired already.
        let core = lab::core(&engine);
        engine.send(Command::SetPaused { paused: true });
        d.tell(at + TELL_EVERY);
        let mut view = engine.view();
        let full = |v: &Arc<crate::api::View>| v.paused && v.nearby.len() == MAX_STRANGERS;
        let v = view.wait_for(full).await.unwrap().clone();
        assert!(v.nearby.iter().all(|n| n.key != "nearby/id-of-beta"));
        assert!(
            core.addrs_of(&v.devices[0].id)
                .contains(&"10.0.0.2:4321".parse().unwrap())
        );

        // They go when their time is up.
        d.on_time(at + NEARBY_FOR);
        assert!(d.known.values().all(|k| k.shown.is_none()) && d.known.len() == MAX_STRANGERS + 1);
        view.wait_for(|v| v.nearby.is_empty()).await.unwrap();
        d.on_time(at + ADDRS_FOR);
        assert!(d.known.is_empty());
        let addrs = core.addrs_of(&v.devices[0].id);
        assert!(addrs.iter().all(|a| a.addr.port() != 4321), "{addrs:?}");
    }

    #[tokio::test]
    async fn nobody_speaks_for_another_sender() {
        let (_dir, engine, mut d) = lab().await;
        let mut now = Instant::now();
        d.pretend(now);
        d.second_place(spot(2, 7), now);
        let real = advert_at("id-of-beta", [10, 0, 0, 2]);
        d.gets(&real, TTL, [10, 0, 0, 2], now);
        // The same ID with another address, and a goodbye in its name.
        d.gets(&advert_at("id-of-beta", LIAR), TTL, LIAR, now);
        assert_eq!(d.addrs("id-of-beta"), ["10.0.0.2:4321", "10.0.0.66:4321"]);
        d.gets(&real, 0, LIAR, now);
        assert_eq!(d.addrs("id-of-beta"), ["10.0.0.2:4321"]);
        // The engine hears the same.
        let core = lab::core(&engine);
        let beta = engine.view().borrow().devices[0].id;
        assert_eq!(core.found_of(&beta).len(), 1);
        // A real goodbye works.
        d.gets(&real, 0, [10, 0, 0, 2], now);
        assert!(d.addrs("id-of-beta").is_empty() && core.found_of(&beta).is_empty());

        // A crowd of liars on one network can't hide it on another.
        d.gets(
            &advert_at("id-of-beta", [10, 0, 7, 2]),
            TTL,
            [10, 0, 7, 2],
            now,
        );
        for i in 100..120 {
            now += Duration::from_millis(100);
            d.gets(
                &advert_at("id-of-beta", [10, 0, 0, i]),
                TTL,
                [10, 0, 0, i],
                now,
            );
        }
        let all = d.addrs("id-of-beta");
        assert!(
            all.len() == MAX_SENDERS && all.contains(&"10.0.7.2:4321".into()),
            "{all:?}"
        );
        assert_eq!(core.found_of(&beta).len(), MAX_SENDERS);

        // A liar who takes a stranger's ID and then uses up its share.
        d.gets(
            &advert_at("stranger", [10, 0, 0, 3]),
            TTL,
            [10, 0, 0, 3],
            now,
        );
        d.gets(&advert_at("stranger", LIAR), TTL, LIAR, now);
        for i in 0..3 * MAX_FROM_ONE {
            now += Duration::from_millis(100);
            d.gets(&advert(&format!("lie{i}")), TTL, LIAR, now);
        }
        assert_eq!(d.addrs("stranger"), ["10.0.0.3:4321"]);
    }

    #[tokio::test]
    async fn a_flood_from_one_sender_silences_nobody_else() {
        let (_dir, _engine, mut d) = lab().await;
        let start = Instant::now();
        d.pretend(start);
        for i in 0..190 {
            d.gets(&advert(&format!("lie{i}")), TTL, LIAR, start);
        }
        assert_eq!(d.places[0].traffic.parsed, MAX_PARSED_FROM_ONE);
        d.gets(&advert("a-stranger"), TTL, [10, 0, 0, 3], start);
        assert_eq!(d.addrs("a-stranger").len(), 1);
        // What is not about us uses up no share.
        let other = SocketAddr::from(([10, 0, 0, 4], d.port));
        for _ in 0..100 {
            d.hear(0, b"noise", other, start);
        }
        d.gets(&advert("another"), TTL, [10, 0, 0, 4], start);
        assert_eq!(d.addrs("another").len(), 1);

        // From everywhere at once there is still an end to it.
        for i in 0..2 * MAX_PARSED {
            d.gets(&advert("z"), TTL, [10, 0, 0, i as u8], start);
        }
        let t = &d.places[0].traffic;
        assert!(
            t.parsed == MAX_PARSED && t.by.len() <= 256,
            "{}",
            t.by.len()
        );
        while d.places[0].deaf_until().is_none() {
            d.hear(0, b"noise", other, start);
        }
        assert_eq!(d.places[0].traffic.read, MAX_READ);
        assert_eq!(d.places[0].deaf_until(), Some(start + SECOND));
        d.on_time(start + SECOND);
        assert_eq!(d.places[0].deaf_until(), None);
        d.gets(&advert("later"), TTL, LIAR, start + SECOND);
        assert_eq!(d.addrs("later").len(), 1);

        // However many ask, there is one answer.
        let before = d.places[0].say;
        for i in 1..20 {
            let from = SocketAddr::from(([10, 0, 0, 100 + i], d.port));
            d.hear(0, &question().unwrap(), from, start + SECOND);
        }
        assert_eq!(before.map_or(1, |s| s.1), d.places[0].say.unwrap().1);
    }

    #[tokio::test]
    async fn the_nearby_list_changes_twice_a_second_at_most() {
        let (_dir, _engine, mut d) = lab().await;
        let start = Instant::now();
        d.pretend(start);
        let mut changes = HashSet::new();
        for i in 0..200 {
            let now = start + Duration::from_millis(20) * i;
            let name = format!("name {i}");
            let a = Advert {
                shown: Some((name, String::new())),
                ..advert("changing")
            };
            d.gets(&a, TTL, [10, 0, 0, 2 + i as u8 % 100], now);
            changes.insert(d.told.unwrap());
        }
        println!("{} changes in four seconds", changes.len());
        assert!((7..=9).contains(&changes.len()), "{}", changes.len());
        // The last one isn't lost.
        assert!(d.untold);
        d.on_time(d.told.unwrap() + TELL_EVERY);
        assert!(!d.untold);
    }

    /// After a change of network, whoever does not answer is gone soon.
    #[tokio::test]
    async fn what_was_heard_before_a_change_has_to_be_confirmed() {
        let (_dir, _engine, mut d) = lab().await;
        let now = Instant::now();
        d.pretend(now);
        let from = [10, 0, 0, 2];
        for id in ["left", "still-here"] {
            d.gets(&advert(id), TTL, from, now);
        }
        // Trying again after an error is no reason to forget anybody.
        d.trouble.retry_at = Some(now);
        d.on_time(now);
        assert!(d.known.values().all(|k| k.until == now + ADDRS_FOR));
        d.pretend(now + SECOND);
        assert_eq!(d.known.len(), 2);
        d.gets(&advert("still-here"), TTL, from, now + 2 * SECOND);
        d.on_time(now + SECOND + CONFIRM);
        assert_eq!(
            d.known.keys().map(|s| &*s.id).collect::<Vec<_>>(),
            ["still-here"]
        );
    }

    /// Whoever copies the ID of a device in the list is heard after it, and may
    /// well answer faster.
    #[tokio::test(start_paused = true)]
    async fn a_code_is_tried_with_the_sender_heard_first() {
        const TRUE: [u8; 4] = [10, 0, 0, 2];
        const GONE: [u8; 4] = [10, 0, 0, 9];
        for (senders, slow) in [([TRUE, LIAR], true), ([GONE, TRUE], false)] {
            let net = MemNet::default();
            let (_dir, engine, _) = lab::alpha(&net).await;
            let (_dir, host, _) = lab::alpha_with(&net, |c| c.net = net.host(&["10.0.0.2"])).await;
            let (_dir, liar, _) = lab::alpha_with(&net, |c| c.net = net.host(&["10.0.0.66"])).await;
            if slow {
                net.route("10.0.0.1", "10.0.0.2")
                    .set_delay(Duration::from_millis(50));
            }
            let mut code = String::new();
            for e in [&liar, &host] {
                e.send(Command::StartPairing);
                let mut view = e.view();
                let v = view.wait_for(|v| v.pairing.is_some()).await.unwrap();
                code = v.pairing.as_ref().unwrap().code.clone().unwrap();
            }

            let mut d = Discovery::new(lab::core(&engine), Mdns::LoopbackOnly, 0);
            let mut now = Instant::now();
            d.pretend(now);
            for from in senders {
                d.gets(
                    &Advert {
                        port: 1,
                        ..advert_at("copied", from)
                    },
                    TTL,
                    from,
                    now,
                );
                now += TELL_EVERY;
            }
            d.on_time(now);
            let target = format!("{KEY}copied");
            engine.send(Command::PairWithCode { target, code });
            let mut view = engine.view();
            let done = |a: &PairingAttempt| *a != PairingAttempt::Connecting;
            let v = view
                .wait_for(|v| v.attempt.as_ref().is_some_and(done))
                .await
                .unwrap();
            let to = match v.attempt.as_ref().unwrap() {
                PairingAttempt::Paired { device, .. } => device,
                other => panic!("{other:?} with {senders:?}"),
            };
            assert_eq!(*to, lab::core(&host).me);
        }
    }

    #[tokio::test]
    async fn no_two_names_on_the_screen_look_the_same() {
        let (_dir, engine, mut d) = lab().await;
        let now = Instant::now();
        d.pretend(now);
        // Beta is paired. The IDs sort the other way round.
        for (i, name) in ["Beta", "Study", "study", "ＯK"].into_iter().enumerate() {
            let a = Advert {
                shown: Some((name.into(), String::new())),
                ..advert(&format!("n{}", 9 - i))
            };
            d.gets(
                &a,
                TTL,
                [10, 0, 0, 10 + i as u8],
                now + Duration::from_millis(i as u64),
            );
        }
        d.tell(now + SECOND);
        let mut view = engine.view();
        let v = view.wait_for(|v| v.nearby.len() == 4).await.unwrap();
        let names: Vec<_> = v.nearby.iter().map(|n| &*n.name).collect();
        assert_eq!(names, ["Beta (2)", "Study", "study (2)", "ＯK"]);
        assert_eq!(v.devices[0].name, "beta");
    }
}
