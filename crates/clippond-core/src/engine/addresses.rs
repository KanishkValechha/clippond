//! Where this device can be reached, and where the others are.

use super::{Core, Mdns};
use crate::{
    discovery::{self, Advert, Iface, NearbyDevice},
    identity::DeviceId,
    lock,
    net::{self, PathAddr},
    wire,
};
use std::{
    collections::{HashMap, HashSet},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Duration,
};
use tokio::time::sleep;

/// What discovery may have us remember. Anybody on the network can feed it.
pub(super) const MAX_FOUND: usize = 64;

pub(super) const MAX_FOUND_ADDRS: usize = 8;
pub(super) const FOUND_FOR_MS: u64 = 10 * 60 * 1000;

/// Between tries to list our own addresses, once that has failed.
pub(super) const ADDRS_RETRY: Duration = Duration::from_secs(5);

/// What discovery said about one device.
pub(super) struct Found {
    pub(super) addrs: Vec<PathAddr>,
    at_ms: u64,
}

impl Core {
    /// Works out where others can reach us, and tells them if that changed.
    pub(super) fn find_addrs(&self) {
        let port = *lock(&self.port);
        let new = match (&self.advertise, port) {
            (Some(a), _) => a.clone(),
            (None, None) => Vec::new(),
            // Listening on one address only, so no other would work.
            (None, Some(p)) if !self.listen.ip().is_unspecified() => {
                vec![PathAddr::lan((self.listen.ip(), p).into())]
            }
            (None, Some(p)) => self.net.local_addrs(p).unwrap_or_else(|_| {
                self.addrs_unknown.notify_one();
                // Most likely they are what they were.
                let mut old = lock(&self.addrs).clone();
                old.iter_mut().for_each(|a| a.addr.set_port(p));
                old
            }),
        };
        let changed = {
            let mut a = lock(&self.addrs);
            let changed = *a != new;
            *a = new;
            changed
        };
        if changed {
            self.tell_status();
            // The link on the screen names them.
            self.dirty.notify_one();
        }
    }

    pub(super) fn network_changed(&self) {
        self.find_addrs();
        self.discovery.rescan.notify_one();
        self.retry_all_now(true, Some(self.timings.send_timeout));
    }

    pub fn addrs_of(&self, id: &DeviceId) -> Vec<PathAddr> {
        let Some(mut out) = self.members.read().get(id).map(|m| m.addrs.clone()) else {
            return Vec::new();
        };
        out.extend(self.found_of(id));
        out.retain(|a| self.may_dial(a));
        // These come from the user, who may point wherever they like.
        out.extend(&self.extra_peers);
        out.sort();
        out.dedup();
        out
    }

    /// Where discovery says it is.
    pub fn found_of(&self, id: &DeviceId) -> Vec<PathAddr> {
        let Some(id) = self.members.read().get(id).map(|m| m.discovery_id.clone()) else {
            return Vec::new();
        };
        let now = self.clock.boot_ms();
        let found = lock(&self.found);
        let fresh = found
            .get(&id)
            .filter(|f| now.saturating_sub(f.at_ms) < FOUND_FOR_MS);
        fresh.map(|f| f.addrs.clone()).unwrap_or_default()
    }

    /// Judges an address that somebody else supplied.
    pub(super) fn may_dial(&self, a: &PathAddr) -> bool {
        // Listening or looking on loopback only means the others are on this
        // computer too.
        let here = self.listen.ip().is_loopback() || self.mdns == Mdns::LoopbackOnly;
        (here && a.addr.ip().is_loopback()) || net::is_elsewhere(a.addr.ip())
    }

    pub fn discovered(&self, discovery_id: &str, addrs: Vec<PathAddr>) {
        if discovery_id.is_empty() || discovery_id.len() > 64 {
            return;
        }
        let mut addrs = addrs;
        addrs.retain(|a| self.may_dial(a));
        addrs.truncate(MAX_FOUND_ADDRS);
        let now = self.clock.boot_ms();
        let known: HashMap<_, _> = {
            let m = self.members.read();
            m.active()
                .map(|(id, m)| (m.discovery_id.clone(), id))
                .collect()
        };
        let news = {
            let mut found = lock(&self.found);
            found.retain(|_, f| now.saturating_sub(f.at_ms) < FOUND_FOR_MS);
            let old = found.remove(discovery_id);
            let had = |a| old.as_ref().is_some_and(|f| f.addrs.contains(a));
            let news = addrs.iter().any(|a| !had(a));
            if !addrs.is_empty() {
                found.insert(discovery_id.to_string(), Found { addrs, at_ms: now });
            }
            let strangers = || found.iter().filter(|(d, _)| !known.contains_key(*d));
            if strangers().count() > MAX_FOUND {
                let first = strangers()
                    .min_by_key(|(_, f)| f.at_ms)
                    .map(|(d, _)| d.clone());
                found.remove(&first.expect("there are many"));
            }
            news
        };
        let id = known.get(discovery_id);
        let peer = id.and_then(|id| lock(&self.peers).get(id).cloned());
        if let Some(p) = peer.filter(|_| news) {
            p.address_found();
        }
    }

    /// Of every paired device.
    pub fn discovery_ids(&self) -> HashSet<String> {
        self.members
            .read()
            .active()
            .map(|(_, m)| m.discovery_id.clone())
            .collect()
    }

    pub fn discovery_id(&self) -> String {
        lock(&self.settings).discovery_id.clone()
    }

    /// Returns whether that is news.
    pub fn set_network_refused(&self, refused: bool) {
        if self.network_refused.swap(refused, Relaxed) != refused {
            self.dirty.notify_one();
        }
    }

    pub fn set_nearby(&self, new: Vec<NearbyDevice>) -> bool {
        let mut nearby = lock(&self.nearby);
        let changed = *nearby != new;
        if changed {
            *nearby = new;
            self.dirty.notify_one();
        }
        changed
    }

    /// What discovery says about us on this interface. Only addresses in its
    /// network, as nobody there should believe any other.
    pub fn advert(&self, here: &Iface) -> Advert {
        let own = |ip: Ipv4Addr| lock(&self.port).map(|p| (ip, p).into());
        let addrs: Vec<SocketAddr> = match (&self.advertise, self.listen.ip()) {
            (Some(all), _) => all.iter().map(|a| a.addr).collect(),
            // Listening on every IPv6 address takes IPv4 too.
            (None, l) if l.is_unspecified() => own(here.ip).into_iter().collect(),
            (None, IpAddr::V4(l)) => own(l).into_iter().collect(),
            (None, IpAddr::V6(_)) => Vec::new(),
        };
        let mut near: Vec<_> = addrs
            .iter()
            .filter_map(|a| match a.ip() {
                IpAddr::V4(ip) if here.has(ip) => Some((ip, a.port())),
                _ => None,
            })
            .collect();
        // The records have room for one port.
        let port = near.first().map_or(0, |(_, p)| *p);
        near.retain(|(_, p)| *p == port);
        let name = self.name();
        let shown = lock(&self.ui).pairing.is_some();
        Advert {
            id: self.discovery_id(),
            port,
            ips: near
                .iter()
                .map(|(ip, _)| *ip)
                .take(discovery::MAX_ADDRS)
                .collect(),
            shown: shown.then(|| (name, wire::clean_name(&self.platform))),
        }
    }
}

pub(super) async fn network_loop(core: Arc<Core>) {
    loop {
        core.net.changed().await;
        core.network_changed();
        // Changes come in bursts. What follows is handled as one more.
        sleep(Duration::from_millis(500)).await;
    }
}

/// Asks for our addresses again until there is an answer.
pub(super) async fn addrs_loop(core: Arc<Core>) {
    loop {
        core.addrs_unknown.notified().await;
        sleep(ADDRS_RETRY).await;
        core.find_addrs();
    }
}
