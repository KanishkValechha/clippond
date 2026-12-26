//! Where a pairing link leads, for the user to judge.

use clippond_core::pairing::PairLink;
use std::net::IpAddr;

#[derive(Clone, PartialEq, Eq, Debug, uniffi::Record)]
pub struct LinkAddress {
    pub address: String,
    pub reach: Reach,
}

/// What is furthest away comes first, as that is what gives a hostile link away.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, uniffi::Enum)]
pub enum Reach {
    Internet,
    Vpn,
    Local,
}

/// Every address in the link. Empty if it is no good. The Mac app judges them the
/// same way, in `popup/`.
#[uniffi::export]
pub fn link_addresses(link: String) -> Vec<LinkAddress> {
    let addrs = link.parse::<PairLink>().map(|l| l.addrs);
    let mut all: Vec<_> = addrs
        .unwrap_or_default()
        .iter()
        .map(|a| LinkAddress {
            address: a.addr.to_string(),
            reach: reach(a.addr.ip().to_canonical()),
        })
        .collect();
    all.sort_by_key(|a| a.reach);
    all
}

fn reach(ip: IpAddr) -> Reach {
    let (tailscale, local) = match ip {
        IpAddr::V4(ip) => (
            ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64,
            ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        ),
        IpAddr::V6(ip) => (
            ip.segments()[..2] == [0xfd7a, 0x115c],
            ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
        ),
    };
    match (tailscale, local) {
        (true, _) => Reach::Vpn,
        (_, true) => Reach::Local,
        _ => Reach::Internet,
    }
}
