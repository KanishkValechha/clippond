//! Who was heard on the network, and for how long to believe it.

use super::{Discovery, NearbyDevice, packets::Announcement};
use crate::discovery::KEY_PREFIX;
use crate::{api::Nearby, net::PathAddr};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashSet},
    net::Ipv4Addr,
    time::Duration,
};
use tokio::time::Instant;

/// Senders to believe about one device. It has one for each interface.
pub(super) const MAX_SENDERS: usize = 4;

/// Unpaired devices to remember, in all and from one sender.
pub(super) const MAX_STRANGERS: usize = 64;

pub(super) const MAX_FROM_ONE: usize = 16;
pub(super) const ADDRS_FOR: Duration = Duration::from_secs(600);

/// The same while somebody shows a pairing window, which can close or crash.
const ASK_NEARBY: Duration = Duration::from_secs(40);

pub(super) const NEARBY_FOR: Duration = Duration::from_secs(100);

/// Every change is drawn, so a liar must not make many.
pub(super) const PUBLISH_EVERY: Duration = Duration::from_millis(500);

/// Who said something about which device, and on which interface. Changing
/// what another said takes a forged sender address.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) struct Source {
    pub(super) id: String,
    iface: u32,
    from: Ipv4Addr,
}

pub(super) struct Known {
    since: Instant,
    heard: Instant,
    pub(super) addrs: Vec<PathAddr>,
    pub(super) until: Instant,
    pub(super) shown: Option<(String, String, Instant)>,
}

/// The one heard longest ago, of those that share the most crowded group.
fn first_to_drop<'a, G: Ord>(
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

impl Discovery {
    pub(super) fn learn(
        &mut self,
        iface: u32,
        from: Ipv4Addr,
        s: Announcement,
        paired: &HashSet<String>,
        now: Instant,
    ) {
        let source = Source {
            id: s.id,
            iface,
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
        self.tell_engine(&source.id);
    }

    pub(super) fn forget(&mut self, s: &Source) {
        if self.known.remove(s).is_some() {
            self.tell_engine(&s.id);
        }
    }

    fn tell_engine(&self, id: &str) {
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
            first_to_drop(same, |s| s.iface)
        } else if paired.contains(&new.id) {
            None
        } else if own.clone().count() >= MAX_FROM_ONE {
            first_to_drop(own, |_| ())
        } else if strangers.clone().count() >= MAX_STRANGERS {
            first_to_drop(strangers, |s| s.from)
        } else {
            None
        };
        if let Some(s) = out {
            self.forget(&s);
        }
    }

    /// Passes on who shows a pairing window.
    pub(super) fn publish_nearby(&mut self, now: Instant) {
        self.unpublished = self.published_at.is_some_and(|t| now < t + PUBLISH_EVERY);
        if self.unpublished {
            return;
        }
        let mut all: Vec<_> = self
            .known
            .iter()
            .filter(|(_, k)| k.shown.is_some())
            .collect();
        // Whoever was here first keeps its name and its place in the list.
        all.sort_by_key(|(_, k)| k.since);
        let mut near: Vec<NearbyDevice> = Vec::new();
        for (s, k) in all {
            let Some((name, platform, _)) = k.shown.clone() else {
                continue;
            };
            if let Some(n) = near.iter_mut().find(|n| n.id == s.id) {
                n.addrs.push(k.addrs.clone());
                continue;
            }
            let device = Nearby {
                key: format!("{KEY_PREFIX}{}", s.id),
                name,
                platform,
            };
            near.push(NearbyDevice {
                id: s.id.clone(),
                device,
                addrs: vec![k.addrs.clone()],
            });
        }
        if !near.is_empty() {
            self.ask_at = self.ask_at.min(now + ASK_NEARBY);
        }
        if self.core.set_nearby(near) {
            self.published_at = Some(now);
        }
    }
}
