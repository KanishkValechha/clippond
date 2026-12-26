mod nearby;
mod packets;
mod sockets;

use super::*;
use super::{
    nearby::{ADDRS_FOR, MAX_FROM_ONE, MAX_SENDERS, MAX_STRANGERS, NEARBY_FOR, PUBLISH_EVERY},
    packets::{
        Advert, Announcement, MAX_ADDRS, MAX_PACKET, MAX_RECORDS, Message, SERVICE, TTL, host,
        instance, is_about_us, name, parse, question,
    },
    sockets::{
        Backoff, GROUP, Iface, IfaceSocket, MAX_PARSED, MAX_PARSED_FROM_ONE, MAX_READ,
        REFUSED_RETRY, RETRY, Traffic, choose,
    },
};
use crate::engine::Mdns;
use crate::{
    api::{Command, PairingAttempt},
    engine::tests as lab,
    testing::MemNet,
};
use if_addrs::{IfAddr, Interface};
use if_addrs::{Ifv4Addr, Ifv6Addr};
use simple_dns::QCLASS;
use simple_dns::{
    CLASS, Name, Packet, QTYPE, Question, ResourceRecord, TYPE,
    rdata::{RData, SRV},
};
use socket2::SockRef;
use std::{
    collections::HashSet,
    io,
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use std::{net::IpAddr, os::fd::AsRawFd};
use tokio::time::Instant;

const fn iface(index: u32, net: u8) -> Iface {
    let mask = Ipv4Addr::new(255, 255, 255, 0);
    Iface {
        index,
        ip: Ipv4Addr::new(10, 0, net, 1),
        mask,
    }
}

const HERE: Iface = iface(1, 0);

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
        self.rescan(now);
        self.sockets[0].iface = HERE;
    }
    /// Another interface, with no socket.
    fn second_socket(&mut self, iface: Iface, now: Instant) {
        self.sockets.push(IfaceSocket {
            iface,
            port: self.port,
            io: None,
            backoff: Backoff::default(),
            refused: false,
            advert: advert("me"),
            announce_at: None,
            announced_at: None,
            traffic: Traffic::new(now),
        });
    }
    fn gets(&mut self, a: &Advert, ttl: u32, from: [u8; 4], now: Instant) {
        let from = SocketAddr::from((from, self.port));
        let is_there = |p: &IfaceSocket| matches!(from, SocketAddr::V4(f) if p.iface.has(*f.ip()));
        let i = self.sockets.iter().position(is_there).unwrap_or(0);
        self.on_packet(i, &a.packet(ttl).unwrap(), from, now);
    }
    fn addrs(&self, id: &str) -> Vec<String> {
        let of = self.known.iter().filter(|(s, _)| s.id == id);
        of.flat_map(|(_, k)| &k.addrs)
            .map(ToString::to_string)
            .collect()
    }
}

const LIAR: [u8; 4] = [10, 0, 0, 66];
