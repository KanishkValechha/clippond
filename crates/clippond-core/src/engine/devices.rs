//! The list of paired devices, and what they tell each other about themselves.

use super::Core;
use crate::{
    api::NoticeKind,
    identity::DeviceId,
    lock,
    members::{Change, parse_addrs},
    net::PathAddr,
    peer::Peer,
    wire::{self, Leaving, Msg},
};
use std::sync::Arc;

impl Core {
    pub fn merge_members(self: &Arc<Self>, from: &Peer, theirs: &wire::Members) {
        let merged = self.members.change(|m| {
            // Removed while this was on its way, so it has no say any more.
            let by = m.get(&from.id)?.shown();
            let root = m.root_of(&from.id);
            let before = m.list.clone();
            let changes = m.merge(self.me, from.id, theirs);
            if changes == [Change::IWasRemoved] {
                // What others were removed for still holds if we pair again.
                m.list.retain(|_, d| d.removed);
            }
            (m.list != before).then_some((changes, by, root, before))
        });
        let Some((changes, by, root, before)) = merged else {
            return;
        };
        for c in changes {
            match c {
                Change::Added(device, name) => {
                    let kind = NoticeKind::DeviceAdded {
                        device,
                        name,
                        by: Some(by.clone()),
                        by_id: Some(from.id),
                    };
                    self.notice(kind, Some((root, true)));
                    self.start_peer(device);
                }
                Change::Removed(device, name) => {
                    // Losing a device that the user paired here must be seen.
                    let by_hand = before
                        .get(&device)
                        .is_some_and(|m| m.introduced_by.is_none());
                    let kind = NoticeKind::DeviceRemoved {
                        device,
                        name,
                        by: Some(by.clone()),
                        by_id: Some(from.id),
                    };
                    self.notice(kind, (!by_hand).then_some((root, false)));
                    self.drop_peer(device);
                }
                Change::IWasRemoved => {
                    self.notice(NoticeKind::RemovedByOther { name: by.clone() }, None);
                    for p in self.all_peers() {
                        self.drop_peer(p.id);
                    }
                }
            }
        }
        self.saver.save_soon();
        self.tell_members(Some(from.id));
        self.dirty.notify_one();
    }

    pub(super) fn tell_members(&self, except: Option<DeviceId>) {
        let m = Msg::Members(self.members_wire());
        for p in self.all_peers() {
            if Some(p.id) != except {
                p.send_to_best(self, m.clone());
            }
        }
    }

    pub(super) fn start_peer(self: &Arc<Self>, id: DeviceId) {
        let mut peers = lock(&self.peers);
        // It may have been removed again already, by somebody else's list.
        if self.members.read().get(&id).is_none() {
            return;
        }
        let peer = Peer::new(self, id);
        let old = peers.insert(id, peer.clone());
        drop(peers);
        if let Some(old) = old {
            old.retire();
        }
        self.spawn(peer.supervise(self.clone()));
    }

    fn drop_peer(&self, id: DeviceId) {
        let gone = {
            let mut peers = lock(&self.peers);
            if self.members.read().get(&id).is_some() {
                return;
            }
            peers.remove(&id)
        };
        self.callers.forget(&id);
        if let Some(p) = gone {
            // Hearing the new list is how it learns that it was removed.
            p.say_goodbye(
                self,
                Leaving::Removed,
                Some(Msg::Members(self.members_wire())),
            );
        }
    }

    pub(super) fn remove(self: &Arc<Self>, id: DeviceId, and_introduced: bool) {
        let removed = self.members.change(|m| {
            let name = m.get(&id)?.shown();
            let more = if and_introduced {
                m.introduced_through(&id)
            } else {
                Vec::new()
            };
            m.remove(&id);
            for i in &more {
                m.remove(i);
            }
            Some((name, more))
        });
        let Some((name, more)) = removed else { return };
        self.saver.save_soon();
        self.drop_peer(id);
        let kind = |device, name| NoticeKind::DeviceRemoved {
            device,
            name,
            by: None,
            by_id: None,
        };
        self.notice(kind(id, name), None);
        for i in more {
            let name = self
                .members
                .read()
                .list
                .get(&i)
                .map(|m| m.shown())
                .unwrap_or_default();
            self.drop_peer(i);
            self.notice(kind(i, name), Some((self.me, false)));
        }
        self.tell_members(None);
    }

    /// Takes in what a device says about itself.
    pub fn learn(
        self: &Arc<Self>,
        id: &DeviceId,
        name: &str,
        addrs: &[String],
        more: Option<(&str, &str)>,
    ) {
        let changed = self.members.change(|members| {
            let Some(before) = members.get(id).cloned() else {
                return false;
            };
            members.rename(id, name);
            let m = members.list.get_mut(id).expect("just seen");
            let addrs = parse_addrs(addrs);
            if !addrs.is_empty() {
                m.addrs = addrs;
            }
            if let Some((platform, discovery_id)) = more {
                m.platform = wire::clean_name(platform);
                m.discovery_id = discovery_id.chars().take(64).collect();
            }
            *m != before
        });
        if changed {
            // It could change all day, and says it again whenever it connects.
            self.saver.save_details_later();
            self.dirty.notify_one();
        }
    }

    pub fn hello(&self, bulk: bool, vpn: bool) -> wire::Hello {
        let s = self.status();
        let (clock_ms, clip) = self.time_and_clip(true);
        wire::Hello {
            minor: wire::MINOR,
            name: s.name,
            platform: self.platform.clone(),
            features: Vec::new(),
            addrs: s.addrs,
            discovery_id: self.discovery_id(),
            bulk,
            paused: s.paused,
            clip,
            clock_ms,
            session: self.session,
            vpn,
            version: env!("CARGO_PKG_VERSION").into(),
        }
    }

    pub fn members_wire(&self) -> wire::Members {
        self.members.read().to_wire()
    }

    pub(super) fn name(&self) -> String {
        if let Some(n) = &lock(&self.ui).name {
            return wire::clean_name(n);
        }
        let chosen = lock(&self.settings).name.clone();
        chosen.unwrap_or_else(|| wire::clean_name(&computer_name()))
    }

    pub(super) fn status(&self) -> wire::Status {
        wire::Status {
            paused: self.is_paused(),
            name: self.name(),
            addrs: lock(&self.addrs).iter().map(PathAddr::to_string).collect(),
        }
    }

    pub(super) fn tell_status(&self) {
        let m = Msg::Status(self.status());
        for p in self.all_peers() {
            p.send_to_best(self, m.clone());
        }
    }
}

/// The computer's own name, as people would write it.
fn computer_name() -> String {
    #[cfg(unix)]
    {
        let mut buf = [0u8; 256];
        // SAFETY: the buffer is valid for its whole length, and the last byte
        // stays zero because it is not offered.
        let r = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len() - 1) };
        if r == 0 {
            let end = buf.iter().position(|b| *b == 0).unwrap_or(0);
            let host = String::from_utf8_lossy(&buf[..end]);
            return host.trim_end_matches(".local").replace('-', " ");
        }
    }
    String::new()
}
