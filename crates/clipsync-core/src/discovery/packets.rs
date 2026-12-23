//! What we say in a packet, and what we believe of one that comes in.

use super::{nearby::MAX_FROM_ONE, sockets::Iface};
use crate::{net::PathAddr, wire};
use simple_dns::{
    CLASS, Label, Name, Packet, PacketFlag, QTYPE, Question, ResourceRecord, TYPE,
    rdata::{PTR, RData, SRV, TXT},
};
use std::net::Ipv4Addr;

pub(super) const SERVICE: [&str; 3] = ["_clipsync", "_tcp", "local"];

/// Of the protocol, as in the ALPN.
const VERSION: &[u8] = b"1";

/// For the caches of others, in seconds. We go by our own times below.
pub(super) const TTL: u32 = 120;

/// What fits an Ethernet frame. Reading names that point to names takes time
/// that grows with the square of the size.
pub(super) const MAX_PACKET: usize = 1500;

pub(super) const MAX_RECORDS: usize = 128;

/// From one sender about one device.
pub const MAX_ADDRS: usize = 2;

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

pub(super) fn name<'a>(labels: &[&'a str]) -> Name<'a> {
    let labels: Vec<_> = labels
        .iter()
        .map(|l| Label::new_unchecked(l.as_bytes()))
        .collect();
    Name::new_with_labels(&labels)
}

pub(super) fn instance(id: &str) -> Name<'_> {
    name(&[id, SERVICE[0], SERVICE[1], SERVICE[2]])
}

pub(super) fn host(id: &str) -> Name<'_> {
    name(&[id, SERVICE[2]])
}

impl Advert {
    pub(super) fn records(&self, ttl: u32) -> simple_dns::Result<Vec<ResourceRecord<'static>>> {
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
    pub(super) fn packet(&self, ttl: u32) -> simple_dns::Result<Vec<u8>> {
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

pub(super) fn question() -> simple_dns::Result<Vec<u8>> {
    let mut p = Packet::new_query(0);
    let kind = QTYPE::TYPE(TYPE::PTR);
    p.questions
        .push(Question::new(name(&SERVICE), kind, CLASS::IN.into(), false));
    p.build_bytes_vec()
}

/// What matters to us in a packet.
#[derive(Debug)]
pub(super) enum Message {
    /// Whether to answer.
    Question(bool),
    Answer(Vec<Announcement>),
}

/// What a sender says about one device.
#[derive(Debug)]
pub(super) struct Announcement {
    pub(super) id: String,
    /// Empty when it leaves.
    pub(super) addrs: Vec<PathAddr>,
    pub(super) shown: Option<(String, String)>,
}

/// Nearly everything that goes round is about somebody else.
pub(super) fn is_about_us(packet: &[u8], me: &str) -> bool {
    let mentions = |s: &str| {
        packet
            .windows(s.len())
            .any(|w| w.eq_ignore_ascii_case(s.as_bytes()))
    };
    mentions(SERVICE[0]) || mentions(me)
}

/// `iface` is where it was heard, as only addresses there are believed.
pub(super) fn parse(packet: &[u8], me: &Advert, iface: &Iface) -> Option<Message> {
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
        return Some(Message::Question(me.is_wanted_by(&p)));
    }
    Some(Message::Answer(announcements(&p, me, iface)))
}

/// What a response says about devices other than us.
fn announcements(p: &Packet, me: &Advert, iface: &Iface) -> Vec<Announcement> {
    let service = name(&SERVICE);
    let mut found: Vec<Announcement> = Vec::new();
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
            || found.len() == MAX_FROM_ONE
            || found.iter().any(|s| s.id == id)
        {
            continue;
        }
        let Some(srv) = srv else {
            found.push(Announcement {
                id,
                addrs: Vec::new(),
                shown: None,
            });
            continue;
        };
        let addr = |a: &ResourceRecord| match &a.rdata {
            RData::A(ip) if a.ttl > 0 && a.name == srv.target => {
                let ip = Ipv4Addr::from(ip.address);
                iface.has(ip).then(|| PathAddr::lan((ip, srv.port).into()))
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
        found.push(Announcement { id, addrs, shown });
    }
    found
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
