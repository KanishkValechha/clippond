//! The list of paired devices, shared between them so that each new device is
//! paired by hand only once.

mod merge;
mod names;
mod roster;
#[cfg(test)]
mod tests;

pub use merge::Change;
pub use names::Names;
pub(crate) use roster::Roster;

use crate::{identity::DeviceId, net::PathAddr, wire};
use names::{looks, numbered};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAX_ADDRS: usize = 16;

/// Paired devices.
const MAX_DEVICES: usize = 64;

/// Records of removed devices, counted apart so that they never crowd out each
/// other.
const MAX_REMOVED: usize = 256;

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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Members {
    /// This device's own epoch.
    pub my_epoch: u64,
    pub list: BTreeMap<DeviceId, Member>,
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
}
