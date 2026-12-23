//! The list as other devices send it, and what to believe of it.

use super::{MAX_DEVICES, MAX_REMOVED, MAX_STEP, Member, Members, parse_addrs};
use crate::{identity::DeviceId, wire};

/// Devices that can be here on the word of one device the user paired by hand,
/// counting those that its introductions introduced in turn.
pub(super) const MAX_INTRODUCED: usize = 16;

/// Beyond this many, only those that are still paired are remembered of the
/// devices behind another, and the one that began it.
const MAX_BEYOND: usize = 16;

#[derive(Debug, PartialEq)]
pub enum Change {
    Added(DeviceId, String),
    Removed(DeviceId, String),
    /// Another device removed this one.
    IWasRemoved,
}

impl Members {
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
        let mut changes = Vec::new();
        // Removals first, because they make room.
        for (id, w) in entries.iter().filter(|(id, w)| *id != me && w.removed) {
            changes.extend(self.merge_removal(*id, w));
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
            changes.push(self.introduce(*id, w, from, by_hand));
        }
        changes
    }

    fn merge_removal(&mut self, id: DeviceId, w: &wire::Member) -> Option<Change> {
        let old = self.list.get(&id);
        // Removing a device we hold always works. Only the epoch is doubted.
        let epoch = w.epoch.min(old.map_or(0, |m| m.epoch).max(MAX_STEP));
        let change = match old {
            Some(m) if (epoch, true) <= (m.epoch, m.removed) => return None,
            Some(m) if !m.removed => Some(Change::Removed(id, m.shown())),
            Some(_) => None,
            None if self.removed().count() >= MAX_REMOVED => return None,
            None => None,
        };
        self.record_removal(id, epoch);
        change
    }

    /// Adds a device on the word of `from`, or `by_hand` if the user once paired
    /// it here.
    fn introduce(
        &mut self,
        id: DeviceId,
        w: &wire::Member,
        from: DeviceId,
        by_hand: bool,
    ) -> Change {
        let root = self.root_of(&from);
        // Whoever brings back one of those behind it is not here because of it.
        let mut beyond: Vec<_> = self.behind(&from).filter(|i| *i != id).collect();
        if by_hand {
            beyond.clear();
        } else if beyond.len() > MAX_BEYOND {
            beyond.retain(|i| *i == root || self.get(i).is_some());
        }
        let name = wire::clean_name(&w.name);
        let copy = self.copy_of(&id, &name);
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
        let change = Change::Added(id, new.shown());
        self.list.insert(id, new);
        change
    }
}
