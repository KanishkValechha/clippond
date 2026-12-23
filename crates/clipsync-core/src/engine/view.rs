//! What the user sees: one complete `View`, made again after every change.

use super::{Core, pairing::Pairing};
use crate::{
    api::{
        ClipKind, Device, LastClip, Nearby, Notice, NoticeKind, PairingAttempt, PairingOffer, View,
    },
    clip::OutClip,
    identity::DeviceId,
    lock,
    members::{Members, Names},
    peer::Peer,
    wire,
};
use clipsync_clipboard::{self as clipboard, Access, ClipId, Format};
use std::sync::{Arc, atomic::Ordering::Relaxed};
use tokio::{sync::watch, task::AbortHandle};

/// Devices that one other added or removed are listed one by one up to here.
/// The rest are counted, so that a flood hides nothing.
const MAX_ALIKE: usize = 4;

pub(super) const PREVIEW_CHARS: usize = 200;

/// How much of a text is looked at for the preview and the kind of clip.
const MAX_INSPECTED: usize = 4096;

pub(super) struct Ui {
    /// From the command line, until the user picks another.
    pub(super) name: Option<String>,
    pub(super) access: Access,
    pub(super) notices: Vec<KeptNotice>,
    pub(super) next_notice: u64,
    pub(super) pairing: Option<Pairing>,
    pub(super) attempt: Option<PairingAttempt>,
    pub(super) joining: Option<AbortHandle>,
    /// KeptNotice between views, since it never changes for one clip.
    pub(super) last: Option<(ClipId, u64, LastClip)>,
}

pub(super) struct KeptNotice {
    pub(super) notice: Notice,
    /// Whose doing it was, and whether it added or removed a device. None for
    /// what must never be lost in a crowd.
    crowd: Option<(DeviceId, bool)>,
}

impl Core {
    pub(super) fn publish(&self) {
        self.update_activity();
        let new = self.current_view();
        self.view.send_if_modified(|old| {
            let changed = **old != new;
            if changed {
                *old = Arc::new(new);
            }
            changed
        });
    }

    fn current_view(&self) -> View {
        let peers = self.all_peers();
        let members = self.members.read().clone();
        let list = &members.list;
        let device = |p: &Arc<Peer>| {
            let introduced = members.introduced_through(&p.id);
            Some(Device {
                introduced,
                ..p.device(self, list.get(&p.id)?)
            })
        };
        let devices = peers.iter().filter_map(device).collect();
        let mut last = self.last_clip();
        // Whoever copied it sees to it that the others get it.
        if let Some(l) = last.as_mut().filter(|l| l.from.is_none()) {
            l.deliveries = peers
                .iter()
                .filter_map(|p| Some((p.id, p.delivery(&l.id)?)))
                .collect();
        }
        let addrs = lock(&self.addrs).clone();
        let (name, port) = (self.name(), *lock(&self.port));
        let nearby = self.nearby_devices(&members);
        let ui = lock(&self.ui);
        View {
            me: self.me,
            name,
            paused: self.is_paused(),
            clipboard: ui.access.clone(),
            port,
            network_refused: self.network_refused.load(Relaxed),
            devices,
            last,
            pairing: ui.pairing.as_ref().map(|p| {
                let offer = lock(&p.offer);
                PairingOffer {
                    link: offer.link(self.me, &addrs, p.expires_at_ms / 1000),
                    code: offer.code(),
                    expires_at_ms: p.expires_at_ms,
                }
            }),
            attempt: ui.attempt.clone(),
            nearby,
            notices: ui.notices.iter().map(|n| n.notice.clone()).collect(),
        }
    }

    /// Devices showing a pairing window that are not paired yet, with names that
    /// differ from those of the paired ones.
    fn nearby_devices(&self, members: &Members) -> Vec<Nearby> {
        let paired = self.discovery_ids();
        let mut names = Names::default();
        for d in members.list.values().filter(|m| !m.removed) {
            names.add(&d.shown());
        }
        lock(&self.nearby)
            .iter()
            .filter(|n| !paired.contains(&n.id))
            .map(|n| Nearby {
                name: names.add(&n.device.name),
                ..n.device.clone()
            })
            .collect()
    }

    fn last_clip(&self) -> Option<LastClip> {
        let (clip, copied_at) = {
            let s = lock(&self.sync);
            let c = s.current.as_ref()?;
            (c.clip.clone()?, c.copied_at.unwrap_or_default())
        };
        let id = clip.meta.id;
        let mut ui = lock(&self.ui);
        if let Some((i, at, last)) = &ui.last
            && (*i, *at) == (id, copied_at)
        {
            return Some(last.clone());
        }
        let age = self.clock.boot_ms().saturating_sub(copied_at);
        let at_ms = self.clock.wall_ms().saturating_sub(age);
        let last = describe(&clip, self.me, at_ms);
        ui.last = Some((id, copied_at, last.clone()));
        Some(last)
    }

    /// Notices stay until the user dismisses them. Those of one `crowd` are
    /// combined once there are many.
    pub(super) fn notice(&self, kind: NoticeKind, crowd: Option<(DeviceId, bool)>) {
        let mut guard = lock(&self.ui);
        let ui = &mut *guard;
        let mut others = 0;
        // Saying the same thing twice helps nobody.
        ui.notices.retain(|n| {
            let same = n.notice.kind == kind;
            others += if same { n.notice.others } else { 0 };
            !same
        });
        if crowd.is_some() {
            let alike = |n: &KeptNotice| n.crowd == crowd;
            if ui.notices.iter().filter(|n| alike(n)).count() >= MAX_ALIKE {
                let at = ui.notices.iter().rposition(alike).expect("just counted");
                others += ui.notices.remove(at).notice.others + 1;
            }
        }
        let id = ui.next_notice;
        ui.next_notice += 1;
        let notice = Notice {
            id,
            at_ms: self.clock.wall_ms(),
            kind,
            others,
        };
        ui.notices.push(KeptNotice { notice, crowd });
        drop(guard);
        self.dirty.notify_one();
    }

    pub fn watch(&self) -> watch::Receiver<Arc<View>> {
        self.view.subscribe()
    }
}

pub(super) fn describe(clip: &OutClip, me: DeviceId, at_ms: u64) -> LastClip {
    let png = clip.data.get(Format::Png);
    let text = clip
        .data
        .as_text()
        .map(|t| &t[..t.floor_char_boundary(MAX_INSPECTED)]);
    let is_link = text.is_some_and(|t| {
        let t = t.trim();
        (t.starts_with("https://") || t.starts_with("http://")) && !t.contains(char::is_whitespace)
    });
    LastClip {
        id: clip.meta.id,
        kind: match (png, is_link) {
            (Some(_), _) => ClipKind::Image,
            (None, true) => ClipKind::Link,
            (None, false) => ClipKind::Text,
        },
        size: clip.meta.size(),
        dimensions: png.and_then(|b| clipboard::png_size(b)),
        from: (clip.meta.origin != me).then_some(clip.meta.origin),
        at_ms,
        deliveries: Vec::new(),
        // Text can come from anywhere, and must not play tricks on the screen.
        preview: text
            .filter(|_| png.is_none())
            .map(|t| wire::one_line(t).chars().take(PREVIEW_CHARS).collect()),
    }
}

pub(super) async fn view_loop(core: Arc<Core>) {
    loop {
        core.dirty.notified().await;
        core.publish();
    }
}
