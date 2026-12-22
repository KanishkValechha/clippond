//! The list of paired devices, shared between them so that each new device is
//! paired by hand only once.

use crate::{identity::DeviceId, lock, net::PathAddr, tls::Trust, wire};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Deref,
    sync::{Arc, Mutex},
};

const MAX_ADDRS: usize = 16;
/// Paired devices.
const MAX_DEVICES: usize = 64;
/// Records of removed devices, counted apart so that they never crowd out each
/// other.
const MAX_REMOVED: usize = 256;
/// Devices that can be here on the word of one device the user paired by hand,
/// counting those that its introductions introduced in turn.
const MAX_INTRODUCED: usize = 16;
/// Beyond this many, only those that are still paired are remembered of the
/// devices behind another, and the one that began it.
const MAX_BEYOND: usize = 16;
/// Each pairing by hand adds one to an epoch, so honest ones stay tiny. A list
/// can't raise one above this, and a pairing can't raise one by more. That
/// leaves room for a pairing by hand to beat anything a list can say.
const MAX_STEP: u64 = 1000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Member {
    pub name: String,
    pub platform: String,
    pub addrs: Vec<PathAddr>,
    #[serde(default)]
    pub discovery_id: String,
    pub epoch: u64,
    #[serde(default)]
    pub removed: bool,
    /// The device whose list brought this one here, and None if the user paired
    /// it on this very device. It is what we saw ourselves, never what a list
    /// claims, so a device can't blame another for what it introduces. It can
    /// still have an honest device pass its introductions on.
    #[serde(default)]
    pub introduced_by: Option<DeviceId>,
    /// Whose word that device was here on at the time, and so on back to one
    /// the user paired by hand, which comes last. Kept here, because the records
    /// of those devices come and go.
    #[serde(default)]
    beyond: Vec<DeviceId>,
    /// Above one if another device had the name first.
    #[serde(default)]
    copy: u32,
    /// The user paired it on this very device. A list can remove it, but if one
    /// brings it back, it is not there on that list's word.
    #[serde(default)]
    by_hand: bool,
    /// The user removed it on this very device.
    #[serde(default)]
    removed_by_hand: bool,
}

impl Member {
    /// Its name as shown here. No two devices look the same.
    pub fn shown(&self) -> String {
        numbered(&self.name, self.copy)
    }
}

/// What makes two names look the same.
fn looks(name: &str) -> String {
    name.to_lowercase().split_whitespace().collect()
}

/// Names on one list, where no two may look the same.
#[derive(Default)]
pub struct Names(BTreeSet<String>);

impl Names {
    /// Which copy of this name another one would be.
    fn copy_of(&self, name: &str) -> u32 {
        if !self.0.contains(&looks(name)) {
            return 0;
        }
        (2..)
            .find(|n| !self.0.contains(&looks(&numbered(name, *n))))
            .expect("few devices")
    }
    /// Returns how to show it.
    pub fn add(&mut self, name: &str) -> String {
        let shown = numbered(name, self.copy_of(name));
        self.0.insert(looks(&shown));
        shown
    }
}

fn numbered(name: &str, copy: u32) -> String {
    match copy {
        0 => name.into(),
        n => format!("{name} ({n})"),
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Members {
    /// This device's own epoch.
    pub my_epoch: u64,
    pub list: BTreeMap<DeviceId, Member>,
}

#[derive(Debug, PartialEq)]
pub enum Change {
    Added(DeviceId, String),
    Removed(DeviceId, String),
    /// Another device removed this one.
    IWasRemoved,
}

pub fn parse_addrs(list: &[String]) -> Vec<PathAddr> {
    list.iter()
        .take(MAX_ADDRS)
        .filter_map(|s| s.parse().ok())
        .collect()
}

impl Members {
    pub fn active(&self) -> impl Iterator<Item = (DeviceId, &Member)> {
        self.list
            .iter()
            .filter(|(_, m)| !m.removed)
            .map(|(i, m)| (*i, m))
    }
    pub fn get(&self, id: &DeviceId) -> Option<&Member> {
        self.list.get(id).filter(|m| !m.removed)
    }

    /// The lowest epoch at which `id` could be paired here again.
    pub fn next_epoch(&self, id: &DeviceId) -> u64 {
        self.list.get(id).map_or(1, |m| {
            if m.removed {
                m.epoch.saturating_add(1)
            } else {
                m.epoch
            }
        })
    }

    /// The device the user paired by hand that `id` is here because of.
    pub fn root_of(&self, id: &DeviceId) -> DeviceId {
        self.behind(id).last().unwrap_or(*id)
    }

    /// Everyone without whom `id` would not be here, nearest first.
    fn behind(&self, id: &DeviceId) -> impl Iterator<Item = DeviceId> {
        let m = self.list.get(id);
        m.into_iter()
            .flat_map(|m| m.introduced_by.into_iter().chain(m.beyond.iter().copied()))
    }

    /// Everything paired here that would not be without `id`.
    pub fn introduced_through(&self, id: &DeviceId) -> Vec<DeviceId> {
        let through = |i: &DeviceId| i != id && self.behind(i).any(|b| b == *id);
        self.active().map(|(i, _)| i).filter(through).collect()
    }

    /// Which copy of this name `id` would be. Whoever has a name keeps it, so
    /// that a device can't take over another's by renaming itself.
    fn copy_of(&self, id: &DeviceId, name: &str) -> u32 {
        let others = self.active().filter(|(i, _)| i != id);
        Names(others.map(|(_, m)| looks(&m.shown())).collect()).copy_of(name)
    }

    /// A device tells us its own name.
    pub fn rename(&mut self, id: &DeviceId, name: &str) {
        let name = wire::clean_name(name);
        if self.get(id).is_none_or(|m| m.name == name) {
            return;
        }
        let copy = self.copy_of(id, &name);
        let m = self.list.get_mut(id).expect("just seen");
        (m.name, m.copy) = (name, copy);
    }

    pub fn has_room(&self, id: &DeviceId) -> bool {
        self.get(id).is_some() || self.active().count() < MAX_DEVICES
    }

    /// Adds a device the user has just paired. The other device's idea of our
    /// epoch matters too, in case it once removed us. False if there is no
    /// room, and then nothing changes.
    pub fn pair(&mut self, id: DeviceId, info: &wire::PairInfo) -> bool {
        if !self.has_room(&id) {
            return false;
        }
        // An absurd claim is ignored, or nothing could ever beat it.
        let mine = self.my_epoch.max(1);
        let theirs = info.your_epoch;
        self.my_epoch = if theirs > mine.saturating_add(MAX_STEP) {
            mine
        } else {
            mine.max(theirs)
        };
        // Only our own record counts here. A device that could name its own
        // epoch could make itself outlast a removal made elsewhere.
        let epoch = self.next_epoch(&id);
        let name = wire::clean_name(&info.name);
        let copy = self.copy_of(&id, &name);
        self.list.insert(
            id,
            Member {
                name,
                platform: wire::clean_name(&info.platform),
                addrs: parse_addrs(&info.addrs),
                discovery_id: info.discovery_id.chars().take(64).collect(),
                epoch,
                removed: false,
                introduced_by: None,
                beyond: Vec::new(),
                copy,
                by_hand: true,
                removed_by_hand: false,
            },
        );
        true
    }

    pub fn remove(&mut self, id: &DeviceId) -> bool {
        let Some(m) = self.list.get_mut(id).filter(|m| !m.removed) else {
            return false;
        };
        m.removed_by_hand = true;
        let epoch = m.epoch;
        self.record_removal(*id, epoch);
        true
    }

    fn record_removal(&mut self, id: DeviceId, epoch: u64) {
        let m = self.list.entry(id).or_insert_with(|| Member {
            name: String::new(),
            platform: String::new(),
            addrs: Vec::new(),
            discovery_id: String::new(),
            epoch,
            removed: true,
            introduced_by: None,
            beyond: Vec::new(),
            copy: 0,
            by_hand: false,
            removed_by_hand: false,
        });
        m.epoch = epoch;
        m.removed = true;
        m.addrs.clear();
        m.discovery_id.clear();
        // Nobody is here because of a record. Those who are know it themselves.
        m.introduced_by = None;
        m.beyond.clear();
        if self.removed().count() > MAX_REMOVED {
            let first = self.removed().filter(|(i, _)| **i != id);
            // What the user did here is the last to be forgotten.
            let first = first.min_by_key(|(_, m)| (m.by_hand || m.removed_by_hand, m.epoch));
            let first = first.map(|(i, _)| *i);
            self.list.remove(&first.expect("there are others"));
        }
    }

    fn removed(&self) -> impl Iterator<Item = (&DeviceId, &Member)> {
        self.list.iter().filter(|(_, m)| m.removed)
    }

    /// Always fits in a frame. A removed device needs only its key and epoch.
    pub fn to_wire(&self) -> wire::Members {
        wire::Members {
            list: self
                .list
                .iter()
                .map(|(id, m)| {
                    let (id, epoch, removed) = (id.0.to_vec(), m.epoch, m.removed);
                    if removed {
                        return wire::Member {
                            id,
                            epoch,
                            removed,
                            ..Default::default()
                        };
                    }
                    wire::Member {
                        id,
                        name: m.name.clone(),
                        platform: m.platform.clone(),
                        addrs: m.addrs.iter().map(|a| a.to_string()).collect(),
                        discovery_id: m.discovery_id.clone(),
                        epoch,
                        removed,
                    }
                })
                .collect(),
        }
    }

    /// Learns from another device's list. `from` is the paired device that sent
    /// it, and nothing it says about itself counts, or a removed device could
    /// undo its own removal.
    pub fn merge(&mut self, me: DeviceId, from: DeviceId, theirs: &wire::Members) -> Vec<Change> {
        let entries: Vec<_> = theirs
            .list
            .iter()
            .take(MAX_DEVICES + MAX_REMOVED)
            .filter_map(|w| Some((DeviceId::from_slice(&w.id)?, w)))
            .filter(|(id, _)| *id != from)
            .collect();
        if entries
            .iter()
            .any(|(id, w)| *id == me && w.removed && w.epoch >= self.my_epoch)
        {
            return vec![Change::IWasRemoved];
        }
        let mut out = Vec::new();
        // Removals first, because they make room.
        for (id, w) in entries.iter().filter(|(id, w)| *id != me && w.removed) {
            let old = self.list.get(id);
            // Removing a device we hold always works. Only the epoch is doubted.
            let epoch = w.epoch.min(old.map_or(0, |m| m.epoch).max(MAX_STEP));
            match old {
                Some(m) if (epoch, true) <= (m.epoch, m.removed) => continue,
                Some(m) if !m.removed => out.push(Change::Removed(*id, m.shown())),
                Some(_) => {}
                None if self.removed().count() >= MAX_REMOVED => continue,
                None => {}
            }
            self.record_removal(*id, epoch);
        }
        let root = self.root_of(&from);
        let from_root = self
            .active()
            .filter(|(i, _)| *i != root && self.root_of(i) == root);
        let mut introduced = from_root.count();
        for (id, w) in entries.iter().filter(|(id, w)| *id != me && !w.removed) {
            if w.epoch > MAX_STEP {
                continue;
            }
            let mut by_hand = false;
            if let Some(m) = self.list.get_mut(id) {
                if w.epoch <= m.epoch {
                    continue;
                }
                if !m.removed {
                    // The device itself tells us its name and addresses.
                    m.epoch = w.epoch;
                    continue;
                }
                // Whoever removes a device and brings it back could otherwise
                // have the user remove it along with them.
                by_hand = m.by_hand && !m.removed_by_hand;
            }
            if (introduced >= MAX_INTRODUCED && !by_hand) || !self.has_room(id) {
                continue;
            }
            introduced += usize::from(!by_hand);
            // Whoever brings back one of those behind it is not here because of it.
            let mut beyond: Vec<_> = self.behind(&from).filter(|i| i != id).collect();
            if by_hand {
                beyond.clear();
            } else if beyond.len() > MAX_BEYOND {
                beyond.retain(|i| *i == root || self.get(i).is_some());
            }
            let name = wire::clean_name(&w.name);
            let copy = self.copy_of(id, &name);
            let new = Member {
                name,
                platform: wire::clean_name(&w.platform),
                addrs: parse_addrs(&w.addrs),
                discovery_id: w.discovery_id.chars().take(64).collect(),
                epoch: w.epoch,
                removed: false,
                introduced_by: (!by_hand).then_some(from),
                beyond,
                copy,
                by_hand,
                removed_by_hand: false,
            };
            out.push(Change::Added(*id, new.shown()));
            self.list.insert(*id, new);
        }
        out
    }
}

/// The list in use, and the keys that TLS lets in because of it. They change
/// together, or a device could be let in after it was removed.
pub(crate) struct Roster {
    members: Mutex<Members>,
    trust: Arc<Trust>,
}

impl Roster {
    pub fn new(members: Members, trust: Arc<Trust>) -> Self {
        let r = Self {
            members: Mutex::new(members),
            trust,
        };
        r.change(|_| {});
        r
    }

    pub fn read(&self) -> impl Deref<Target = Members> {
        lock(&self.members)
    }

    pub fn change<T>(&self, f: impl FnOnce(&mut Members) -> T) -> T {
        let mut m = lock(&self.members);
        let done = f(&mut m);
        self.trust.set(m.active().map(|(id, _)| id));
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Threads that keep pairing and removing their own devices. Whatever one of
    /// them does must not bring back what another has just removed.
    #[test]
    fn only_paired_devices_are_ever_trusted() {
        let trust = Arc::new(Trust::default());
        let roster = Roster::new(Members::default(), trust.clone());
        std::thread::scope(|s| {
            for n in 1..=4 {
                let (roster, trust) = (&roster, &trust);
                s.spawn(move || {
                    for _ in 0..5000 {
                        roster.change(|m| m.pair(dev(n), &info("x")));
                        assert!(trust.contains(&dev(n)));
                        roster.change(|m| m.remove(&dev(n)));
                        assert!(!trust.contains(&dev(n)));
                    }
                });
            }
        });
    }

    fn info(name: &str) -> wire::PairInfo {
        wire::PairInfo {
            name: name.into(),
            your_epoch: 1,
            ..Default::default()
        }
    }
    fn dev(n: u8) -> DeviceId {
        DeviceId([n; 32])
    }

    #[test]
    fn removal_beats_introduction_and_repairing_beats_removal() {
        let (a, b, c) = (dev(1), dev(2), dev(3));
        let mut ma = Members {
            my_epoch: 1,
            ..Default::default()
        };
        let mut mb = Members {
            my_epoch: 1,
            ..Default::default()
        };
        ma.pair(b, &info("B"));
        ma.pair(c, &info("C"));
        mb.pair(a, &info("A"));
        assert_eq!(
            mb.merge(b, a, &ma.to_wire()),
            vec![Change::Added(c, "C".into())]
        );
        assert!(ma.remove(&c));
        // B has not heard yet and introduces C again.
        assert!(ma.merge(a, b, &mb.to_wire()).is_empty());
        assert!(ma.get(&c).is_none());
        assert_eq!(
            mb.merge(b, a, &ma.to_wire()),
            vec![Change::Removed(c, "C".into())]
        );
        // The user pairs C again on purpose.
        assert_eq!(ma.next_epoch(&c), 2);
        ma.pair(c, &info("C"));
        assert_eq!(
            mb.merge(b, a, &ma.to_wire()),
            vec![Change::Added(c, "C".into())]
        );
    }

    #[test]
    fn a_removed_device_learns_it_and_can_return() {
        let (a, c) = (dev(1), dev(3));
        let mut ma = Members {
            my_epoch: 1,
            ..Default::default()
        };
        let mut mc = Members {
            my_epoch: 1,
            ..Default::default()
        };
        ma.pair(c, &info("C"));
        ma.remove(&c);
        assert_eq!(mc.merge(c, a, &ma.to_wire()), vec![Change::IWasRemoved]);
        let mut i = info("A");
        i.your_epoch = ma.next_epoch(&c);
        mc.pair(a, &i);
        ma.pair(c, &info("C"));
        assert!(mc.merge(c, a, &ma.to_wire()).is_empty());
    }

    fn entry(id: DeviceId, epoch: u64, removed: bool) -> wire::Member {
        wire::Member {
            id: id.0.to_vec(),
            name: "x".into(),
            epoch,
            removed,
            ..Default::default()
        }
    }
    fn list(list: Vec<wire::Member>) -> wire::Members {
        wire::Members { list }
    }
    /// A device with an id outside the range `dev` gives.
    fn stranger(n: usize) -> DeviceId {
        let mut id = [0xff; 32];
        id[..8].copy_from_slice(&(n as u64).to_be_bytes());
        DeviceId(id)
    }
    /// Both users press the buttons.
    fn pair_up(a: DeviceId, ma: &mut Members, b: DeviceId, mb: &mut Members) {
        let says = |m: &Members, to| wire::PairInfo {
            your_epoch: m.next_epoch(&to),
            ..info("paired")
        };
        let (from_a, from_b) = (says(ma, b), says(mb, a));
        assert!(ma.pair(b, &from_b) && mb.pair(a, &from_a));
    }

    #[test]
    fn a_removed_device_cannot_bring_itself_back() {
        let (a, b, x) = (dev(1), dev(2), dev(9));
        let mut mb = Members::default();
        mb.pair(a, &info("A"));
        mb.pair(x, &info("X"));
        // A has removed X, and B has not heard yet.
        assert_eq!(mb.merge(b, x, &list(vec![entry(x, 2, false)])), vec![]);
        assert_eq!(mb.merge(b, x, &list(vec![entry(x, 2, true)])), vec![]);
        assert_eq!(mb.get(&x).unwrap().epoch, 1);
        let gone = mb.merge(b, a, &list(vec![entry(x, 1, true)]));
        assert_eq!(gone, vec![Change::Removed(x, "X".into())]);
        // The same words from anyone else are an introduction.
        assert_eq!(mb.merge(b, a, &list(vec![entry(x, 2, false)])).len(), 1);
    }

    #[test]
    fn only_the_user_ends_what_the_user_paired() {
        let (a, bad, x) = (dev(1), dev(8), dev(9));
        let away_and_back = |m: &mut Members, epoch| {
            m.merge(a, bad, &list(vec![entry(x, epoch, true)]));
            assert!(m.get(&x).is_none());
            m.merge(a, bad, &list(vec![entry(x, epoch + 1, false)]));
            assert!(m.get(&x).is_some());
        };
        let mut ma = Members::default();
        ma.pair(bad, &info("Bad"));
        ma.pair(x, &info("X"));
        away_and_back(&mut ma, 1);
        assert_eq!((ma.root_of(&x), ma.introduced_through(&bad)), (x, vec![]));
        // Also after it has been saved.
        let saved = serde_json::to_vec(&ma).unwrap();
        ma = serde_json::from_slice(&saved).unwrap();
        away_and_back(&mut ma, 2);
        assert_eq!(ma.introduced_through(&bad), vec![]);
        // Once the user has removed it here, it is there on the other's word.
        ma.remove(&x);
        ma.merge(a, bad, &list(vec![entry(x, 4, false)]));
        assert_eq!(ma.introduced_through(&bad), vec![x]);
        away_and_back(&mut ma, 4);
        assert_eq!(ma.introduced_through(&bad), vec![x]);
        // And until they pair it by hand again.
        ma.pair(x, &info("X"));
        away_and_back(&mut ma, 5);
        assert_eq!(ma.introduced_through(&bad), vec![]);
    }

    #[test]
    fn absurd_epochs_change_nothing_that_lasts() {
        let (a, b, c, x) = (dev(1), dev(2), dev(3), dev(9));
        let (mut ma, mut mc) = (Members::default(), Members::default());
        pair_up(a, &mut ma, c, &mut mc);
        ma.pair(x, &info("X"));
        for epoch in [MAX_STEP + 1, u64::MAX] {
            // Known, unknown, and removed.
            let all = [c, b].map(|d| entry(d, epoch, false)).to_vec();
            assert_eq!(ma.merge(a, x, &list(all)), vec![]);
        }
        assert_eq!((ma.get(&c).unwrap().epoch, ma.get(&b)), (1, None));
        // The largest epoch a list can give is allowed, and can be beaten.
        assert_eq!(
            ma.merge(a, x, &list(vec![entry(b, MAX_STEP, false)])).len(),
            1
        );
        let out = ma.merge(
            a,
            x,
            &list(vec![entry(c, u64::MAX, true), entry(b, u64::MAX, true)]),
        );
        assert_eq!(out.len(), 2, "a removal always works");
        assert_eq!(
            ma.merge(a, x, &list(vec![entry(c, u64::MAX, true)])),
            vec![]
        );
        assert_eq!(ma.next_epoch(&c), MAX_STEP + 1);
        pair_up(a, &mut ma, c, &mut mc);
        assert_eq!(
            ma.merge(a, x, &list(vec![entry(c, MAX_STEP, true)])),
            vec![]
        );
        assert_eq!(
            (ma.get(&c).unwrap().epoch, mc.my_epoch),
            (MAX_STEP + 1, MAX_STEP + 1)
        );

        // An honest removal at that height is obeyed too.
        let mut later = ma.clone();
        assert_eq!(
            later
                .merge(a, x, &list(vec![entry(c, MAX_STEP + 1, true)]))
                .len(),
            1
        );
        assert_eq!(later.next_epoch(&c), MAX_STEP + 2);

        // The same through a pairing by hand.
        for (theirs, mine) in [
            (MAX_STEP + 1, MAX_STEP + 1),
            (MAX_STEP + 2, 1),
            (u64::MAX, 1),
        ] {
            let mut m = Members::default();
            assert!(m.pair(
                x,
                &wire::PairInfo {
                    your_epoch: theirs,
                    ..info("X")
                }
            ));
            assert_eq!((m.my_epoch, m.get(&x).unwrap().epoch), (mine, 1));
        }
        // Even a damaged file can't make it overflow.
        ma.list.get_mut(&c).unwrap().epoch = u64::MAX;
        ma.remove(&c);
        assert!(ma.pair(c, &info("C")));
    }

    #[test]
    fn what_the_peer_says_our_epoch_is_silences_old_removals() {
        let (a, c, d) = (dev(1), dev(3), dev(4));
        let (mut ma, mut mc) = (Members::default(), Members::default());
        pair_up(a, &mut ma, c, &mut mc);
        ma.remove(&c);
        pair_up(a, &mut ma, c, &mut mc);
        assert_eq!((mc.my_epoch, ma.get(&c).unwrap().epoch), (2, 2));
        mc.pair(d, &info("D"));
        // D still has the old removal.
        assert_eq!(mc.merge(c, d, &list(vec![entry(c, 1, true)])), vec![]);
        assert_eq!(mc.active().count(), 2);
        let now = list(vec![entry(a, 5, true), entry(c, 2, true)]);
        assert_eq!(mc.merge(c, d, &now), vec![Change::IWasRemoved]);
        assert_eq!(mc.merge(c, d, &list(vec![entry(c, 9, false)])), vec![]);
    }

    #[test]
    fn a_full_list_takes_no_more_and_still_hears_removals() {
        let (a, b) = (dev(1), dev(2));
        let mut ma = Members::default();
        // One device can't fill it, so there are four.
        let four = [b, dev(6), dev(7), dev(8)];
        for (n, id) in four.into_iter().enumerate() {
            ma.pair(id, &info(&format!("B{n}")));
        }
        let many = list((0..200).map(|n| entry(stranger(n), 1, false)).collect());
        let added = four.map(|from| ma.merge(a, from, &many).len());
        assert_eq!(added, [16, 16, 16, MAX_DEVICES - 4 - 48]);
        assert_eq!(ma.active().count(), MAX_DEVICES);
        // By hand too, without touching anything.
        let before = (ma.my_epoch, ma.list.clone());
        assert!(!ma.has_room(&dev(5)));
        assert!(!ma.pair(
            dev(5),
            &wire::PairInfo {
                your_epoch: 7,
                ..info("E")
            }
        ));
        assert_eq!((ma.my_epoch, &ma.list), (before.0, &before.1));
        // One it has can be paired again.
        assert!(ma.pair(b, &info("B")));

        // A removal in the same list makes room, whatever the order.
        let swap = list(vec![entry(dev(5), 1, false), entry(stranger(0), 1, true)]);
        assert_eq!(ma.merge(a, b, &swap).len(), 2);
        assert!(ma.get(&dev(5)).is_some() && ma.get(&stranger(0)).is_none());
        // Bringing back a removed one needs room as well.
        assert_eq!(
            ma.merge(a, b, &list(vec![entry(stranger(0), 2, false)])),
            vec![]
        );
        assert_eq!(ma.active().count(), MAX_DEVICES);
    }

    #[test]
    fn removal_records_are_bounded_and_never_hide_a_removal() {
        let (a, b, c, d) = (dev(1), dev(2), dev(3), dev(4));
        let mut ma = Members::default();
        for x in [b, c, d] {
            ma.pair(x, &info("mine"));
        }
        ma.remove(&d);
        // Two devices that lists brought and took away, before and after.
        let (e, f) = (dev(6), dev(5));
        ma.merge(a, b, &list(vec![entry(e, 1, false), entry(f, 1, false)]));
        ma.merge(a, b, &list(vec![entry(e, 1, true)]));
        // B floods it, a list at a time.
        for round in 0..5 {
            let ids = (0..300).map(|n| stranger(round * 1000 + n));
            ma.merge(a, b, &list(ids.map(|x| entry(x, 900, true)).collect()));
        }
        assert_eq!(ma.removed().count(), MAX_REMOVED);
        assert!(
            ma.list.contains_key(&e),
            "unknown devices pushed out a real removal"
        );
        // Devices that were held are recorded even so.
        ma.merge(a, b, &list(vec![entry(f, 1, true)]));
        assert!(ma.list[&f].removed, "a removal was forgotten at once");
        for round in 0..20 {
            let ids: Vec<_> = (0..16)
                .map(|n| stranger(90_000 + round * 100 + n))
                .collect();
            let all = |removed| list(ids.iter().map(|x| entry(*x, 900, removed)).collect());
            assert_eq!(ma.merge(a, b, &all(false)).len(), 16);
            assert_eq!(ma.merge(a, b, &all(true)).len(), 16);
            assert_eq!(ma.removed().count(), MAX_REMOVED);
        }
        assert!(ma.list[&d].removed, "the user's own removal was forgotten");
        assert_eq!(ma.merge(a, b, &list(vec![entry(c, 1, true)])).len(), 1);
        assert!(ma.list[&c].removed);
        assert_eq!(ma.removed().count(), MAX_REMOVED);

        // Someone who still has C hears of it, though it is one of hundreds.
        let mut mb = Members::default();
        mb.pair(a, &info("A"));
        mb.pair(DeviceId([0xff; 32]), &info("last"));
        ma.pair(DeviceId([0xff; 32]), &info("last"));
        ma.remove(&DeviceId([0xff; 32]));
        let heard = mb.merge(b, a, &ma.to_wire());
        assert!(heard.contains(&Change::Removed(DeviceId([0xff; 32]), "last".into())));
    }

    #[test]
    fn the_largest_list_fits_in_a_frame_and_is_read_to_the_end() {
        let (a, b) = (dev(1), dev(2));
        let long = |c: char| c.to_string().repeat(200);
        let addr = "vpn:[ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff%4294967295]:65535";
        let mut ma = Members::default();
        for n in 0..MAX_DEVICES + MAX_REMOVED {
            let big = wire::PairInfo {
                name: long('\u{1f600}'),
                platform: long('\u{1f600}'),
                addrs: vec![addr.into(); 40],
                discovery_id: long('\u{1f600}'),
                your_epoch: 1,
            };
            assert!(ma.pair(stranger(n), &big));
            assert_eq!(ma.get(&stranger(n)).unwrap().addrs.len(), MAX_ADDRS);
            if n < MAX_REMOVED {
                ma.remove(&stranger(n));
            }
        }
        let frame = wire::encode(wire::Msg::Members(ma.to_wire()));
        assert!(frame.len() <= wire::MAX_FRAME, "{}", frame.len());
        let Ok(Some(wire::Msg::Members(read))) = wire::decode(frame.freeze().split_off(4)) else {
            panic!("a full list must be readable")
        };
        let mut mb = Members::default();
        mb.pair(a, &info("A"));
        assert_eq!(read.list.len(), MAX_DEVICES + MAX_REMOVED);
        // The devices come last in it, after every record of a removal.
        assert_eq!(mb.merge(b, a, &read).len(), MAX_INTRODUCED);
        assert_eq!(mb.removed().count(), MAX_REMOVED);
    }

    #[test]
    fn introductions_are_counted_by_the_device_paired_by_hand() {
        let (a, b, x) = (dev(1), dev(2), dev(9));
        let mut ma = Members::default();
        ma.pair(b, &info("B"));
        ma.pair(x, &info("X"));
        let some = |from: usize, n| {
            list(
                (from..from + n)
                    .map(|n| entry(stranger(n), 1, false))
                    .collect::<Vec<_>>(),
            )
        };
        // X brings ten, one of those brings the rest, and that is all of them.
        assert_eq!(ma.merge(a, x, &some(0, 10)).len(), 10);
        assert_eq!(ma.merge(a, stranger(3), &some(100, 40)).len(), 6);
        assert_eq!(ma.merge(a, x, &some(200, 40)).len(), 0);
        assert_eq!(ma.merge(a, stranger(100), &some(200, 40)).len(), 0);
        // B's are its own affair.
        assert_eq!(ma.merge(a, b, &some(300, 1)).len(), 1);
        assert_eq!(ma.list[&stranger(3)].introduced_by, Some(x));
        assert_eq!(ma.list[&stranger(100)].introduced_by, Some(stranger(3)));
        assert_eq!(ma.root_of(&stranger(100)), x);

        // Its word that B brought them counts for nothing, as it can't say so.
        // Naming a device that is here changes nothing about it either.
        ma.merge(
            a,
            x,
            &list(vec![entry(b, 5, false), entry(stranger(300), 5, false)]),
        );
        assert_eq!(ma.list[&b].introduced_by, None);
        assert_eq!(ma.list[&stranger(300)].introduced_by, Some(b));

        // Going through one that has been removed still leads to X.
        ma.remove(&stranger(3));
        let through = ma.introduced_through(&x);
        assert_eq!(through.len(), 15);
        assert!(!through.contains(&b) && !through.contains(&stranger(300)));
        // Pairing one by hand makes it the user's own.
        ma.pair(stranger(100), &info("mine"));
        assert_eq!(ma.introduced_through(&x).len(), 14);

        // Survives being saved, and older files can still be read.
        let saved = serde_json::to_string(&ma).unwrap();
        let read: Members = serde_json::from_str(&saved).unwrap();
        assert_eq!(read.list, ma.list);
    }

    #[test]
    fn devices_that_brought_each_other_back_still_count_for_the_first() {
        let (a, b, x, y) = (dev(1), dev(2), dev(8), dev(9));
        let mut ma = Members::default();
        ma.pair(b, &info("B"));
        ma.merge(a, b, &list(vec![entry(x, 1, false)]));
        ma.merge(a, x, &list(vec![entry(y, 1, false)]));
        ma.merge(a, b, &list(vec![entry(x, 1, true)]));
        ma.merge(a, y, &list(vec![entry(x, 2, false)]));
        assert_eq!(ma.list[&x].introduced_by, Some(y));
        assert_eq!((ma.root_of(&x), ma.root_of(&y)), (b, b));
        assert_eq!(
            (ma.introduced_through(&x), ma.introduced_through(&y)),
            (vec![y], vec![x])
        );
        assert_eq!(ma.introduced_through(&b), [x, y]);
    }

    /// Whose word a device is here on must not depend on records that come and
    /// go. Compared with a memory that never forgets, while devices are paired,
    /// removed, brought back by others and pushed out of the records.
    #[test]
    fn who_brought_a_device_is_never_forgotten() {
        let (seed, mut next) = noise();
        for story in 0..100 {
            let me = dev(0);
            let mut m = Members::default();
            // Everyone behind each device that is here, nearest first.
            let mut behind = BTreeMap::<DeviceId, Vec<DeviceId>>::new();
            let mut by_hand = BTreeSet::new();
            let mut floods = 0;
            for step in 0..80 {
                let x = dev(1 + next(13) as u8);
                let here: Vec<_> = behind.keys().copied().collect();
                let from = here.get(next(here.len().max(1))).copied();
                let epoch = m.list.get(&x).map_or(0, |r| r.epoch) + 1;
                match (next(12), from) {
                    (0, _) | (_, None) => {
                        assert!(m.pair(x, &info("x")));
                        behind.insert(x, Vec::new());
                        by_hand.insert(x);
                    }
                    (1, _) => {
                        if m.remove(&x) {
                            by_hand.remove(&x);
                        }
                        behind.remove(&x);
                    }
                    (2, Some(from)) => {
                        for i in m.introduced_through(&from) {
                            m.remove(&i);
                            by_hand.remove(&i);
                        }
                        behind.retain(|_, b| !b.contains(&from));
                        assert_eq!(m.active().count(), behind.len());
                    }
                    // Pushes out every record that a list can.
                    (3, Some(from)) => {
                        let mut full = false;
                        while !full {
                            full = m.removed().count() == MAX_REMOVED;
                            floods += 1;
                            let ids = (0..16).map(|n| stranger(floods * 100 + n));
                            let mut all: Vec<_> = ids.map(|i| entry(i, 900, false)).collect();
                            m.merge(me, from, &list(all.clone()));
                            all.iter_mut().for_each(|w| w.removed = true);
                            m.merge(me, from, &list(all));
                        }
                    }
                    (4..=6, Some(from)) if x != from => {
                        m.merge(me, from, &list(vec![entry(x, epoch, true)]));
                        behind.remove(&x);
                    }
                    (_, Some(from)) if x != from => {
                        let new = m.get(&x).is_none();
                        m.merge(me, from, &list(vec![entry(x, epoch, false)]));
                        if new && by_hand.contains(&x) {
                            behind.insert(x, Vec::new());
                        } else if new {
                            let mut b = vec![from];
                            b.extend(behind[&from].iter().filter(|i| **i != x));
                            behind.insert(x, b);
                        }
                    }
                    _ => {}
                }
                let at = format!("seed {seed}, story {story}, step {step}");
                let here: Vec<_> = m.active().map(|(i, _)| i).collect();
                assert_eq!(here, behind.keys().copied().collect::<Vec<_>>(), "{at}");
                for n in 1..=13 {
                    let x = dev(n);
                    let through = behind
                        .iter()
                        .filter(|(_, b)| b.contains(&x))
                        .map(|(i, _)| *i);
                    assert_eq!(
                        m.introduced_through(&x),
                        through.collect::<Vec<_>>(),
                        "{at}"
                    );
                    if let Some(b) = behind.get(&x) {
                        assert_eq!(m.root_of(&x), *b.last().unwrap_or(&x), "{at}");
                    }
                }
            }
        }
    }

    /// One device brings another and is removed by it, over and over. Records of
    /// the dead must neither pile up nor hide who began it.
    #[test]
    fn a_long_line_of_introductions_stays_short_and_counts_for_its_first() {
        let (a, x) = (dev(1), dev(9));
        let mut ma = Members::default();
        ma.pair(x, &info("X"));
        let mut from = x;
        for n in 0..1000 {
            assert_eq!(
                ma.merge(a, from, &list(vec![entry(stranger(n), 1, false)]))
                    .len(),
                1
            );
            if n > 0 {
                ma.merge(a, x, &list(vec![entry(stranger(n - 1), 1, true)]));
            }
            from = stranger(n);
            assert_eq!(
                (ma.root_of(&from), ma.introduced_through(&x)),
                (x, vec![from])
            );
        }
        assert!(serde_json::to_vec(&ma).unwrap().len() < 150_000);
        // All of them count as X's, which has fifteen places left.
        let many = (2000..2040).map(|n| entry(stranger(n), 1, false)).collect();
        assert_eq!(ma.merge(a, from, &list(many)).len(), MAX_INTRODUCED - 1);
        // Even when the first itself has gone.
        ma.remove(&x);
        for n in 3000..3100 {
            ma.remove(&stranger(2000));
            ma.merge(a, from, &list(vec![entry(stranger(n), 1, false)]));
            ma.remove(&from);
            from = stranger(n);
            assert_eq!(ma.root_of(&from), x);
        }
    }

    /// Different on every run.
    fn noise() -> (u64, impl FnMut(usize) -> usize) {
        let seed = u64::from(getrandom::u32().unwrap()) | 1;
        let mut x = seed;
        let next = move |n: usize| {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (x >> 33) as usize % n
        };
        (seed, next)
    }

    #[test]
    fn no_two_devices_look_the_same() {
        let (a, b, x) = (dev(1), dev(2), dev(9));
        let mut ma = Members::default();
        ma.pair(b, &info("Beta"));
        ma.pair(x, &info("x"));
        let mut e = entry(dev(5), 1, false);
        e.name = " be ta".into();
        let out = ma.merge(a, x, &list(vec![e]));
        assert_eq!(out, vec![Change::Added(dev(5), "be ta (2)".into())]);
        ma.pair(dev(6), &info("BETA"));
        // Renaming takes nobody's place, whatever it picks.
        for (name, shown) in [
            ("beta", "beta (4)"),
            ("Beta (3)", "Beta (3) (2)"),
            ("y", "y"),
            ("beta", "beta (4)"),
        ] {
            ma.rename(&x, name);
            assert_eq!(ma.get(&x).unwrap().shown(), shown);
        }
        let shown = [b, dev(5), dev(6)].map(|d| ma.get(&d).unwrap().shown());
        assert_eq!(shown, ["Beta", "be ta (2)", "BETA (3)"]);
        // Others hear the real name and work out their own.
        assert!(ma.to_wire().list.iter().all(|m| !m.name.contains('(')));
        // One that is alone with its name again keeps what people got used to.
        ma.remove(&b);
        ma.rename(&dev(6), "BETA");
        assert_eq!(ma.get(&dev(6)).unwrap().shown(), "BETA (3)");
        ma.pair(b, &info("Beta"));
        assert_eq!(ma.get(&b).unwrap().shown(), "Beta");
    }

    #[test]
    fn hostile_details_are_cut_to_size() {
        let (a, b, c) = (dev(1), dev(2), dev(3));
        let mut ma = Members::default();
        ma.pair(b, &info("B"));
        let mut e = entry(c, 1, false);
        e.name = "\u{200b}\n".into();
        e.platform = "p".repeat(1000);
        e.discovery_id = "d".repeat(1000);
        e.addrs = vec!["nonsense".into(); 10];
        e.addrs.extend(vec!["10.0.0.1:1".to_string(); 90]);
        let mut short = entry(c, 1, false);
        short.id.pop();
        let out = ma.merge(a, b, &list(vec![short, e]));
        assert_eq!(out, vec![Change::Added(c, "Unnamed device".into())]);
        let m = ma.get(&c).unwrap();
        assert_eq!(
            (m.platform.len(), m.discovery_id.len(), m.addrs.len()),
            (60, 64, 6)
        );
    }

    /// Whatever a paired device has said, removing it and pairing by hand must
    /// put everything right.
    #[test]
    fn honest_devices_recover_from_anything_a_paired_one_says() {
        let ids = [dev(1), dev(2), dev(3)];
        let x = dev(9);
        let hears = |m: &mut Members, me, from, theirs: &wire::Members| {
            // As the engine does.
            if m.get(&from).is_some() && m.merge(me, from, theirs) == [Change::IWasRemoved] {
                m.list.retain(|_, d| d.removed);
            }
        };
        let gossip = |m: &mut [Members; 3]| {
            for _ in 0..3 {
                for (i, j) in [(0, 1), (1, 0), (0, 2), (2, 0), (1, 2), (2, 1)] {
                    if m[i].get(&ids[j]).is_some() && m[j].get(&ids[i]).is_some() {
                        let says = m[i].to_wire();
                        hears(&mut m[j], ids[j], ids[i], &says);
                    }
                }
            }
        };
        let hand = |m: &mut [Members; 3], i: usize, j: usize| {
            let (left, right) = m.split_at_mut(j);
            pair_up(ids[i], &mut left[i], ids[j], &mut right[0]);
        };
        let mut seed = 1u64;
        let mut next = |n: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        const EPOCHS: [u64; 10] = [0, 1, 2, 3, 999, 1000, 1001, 2001, u64::MAX - 1, u64::MAX];
        for _ in 0..1000 {
            let mut m = [(); 3].map(|()| Members::default());
            for (i, j) in [(0, 1), (0, 2), (1, 2)] {
                hand(&mut m, i, j);
            }
            for m in &mut m {
                let e = EPOCHS[next(10)];
                m.pair(
                    x,
                    &wire::PairInfo {
                        your_epoch: e,
                        ..info("X")
                    },
                );
            }
            for _ in 0..next(12) {
                let who = [ids[0], ids[1], ids[2], x, dev(20), dev(21)];
                let says = (0..1 + next(4))
                    .map(|_| entry(who[next(6)], EPOCHS[next(10)], next(2) == 0))
                    .collect();
                let to = next(3);
                hears(&mut m[to], ids[to], x, &list(says));
                if next(3) == 0 {
                    gossip(&mut m);
                }
            }
            // X may have had the first device drop everyone, itself included, so
            // the user removes it wherever it turns up. Once has to be enough.
            // A lie another device has yet to pass on can undo a pairing, so
            // the user may have to pair two devices again, but only once.
            let mut gone = m[0].remove(&x);
            for (i, j) in [(0, 1), (0, 2), (1, 2)].repeat(2) {
                if m[i].get(&ids[j]).is_none() || m[j].get(&ids[i]).is_none() {
                    hand(&mut m, i, j);
                }
                gossip(&mut m);
                let seen = m[0].remove(&x);
                assert!(!(gone && seen), "X came back after being removed");
                gone |= seen;
                gossip(&mut m);
            }
            for (i, m) in m.iter().enumerate() {
                assert!(m.get(&x).is_none(), "X is back");
                let others = ids.iter().filter(|id| **id != ids[i]);
                assert!(
                    others.clone().all(|id| m.get(id).is_some()),
                    "{i} lost one: {m:?}"
                );
            }
        }
    }
}
