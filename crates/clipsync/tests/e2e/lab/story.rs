//! What a daemon has said since it started, and when.

use super::{ClipId, now};
use clipsync_core::{
    api::{Delivery, Device, DeviceState, Event, Stage, View},
    control::Reply,
    identity::DeviceId,
};
use std::collections::HashMap;

/// Everything a daemon has reported so far.
#[derive(Default)]
pub struct Story {
    pub view: Option<View>,
    /// Clips copied here, and when that was noticed.
    pub copies: Vec<(ClipId, u64)>,
    pub stages: HashMap<ClipId, Vec<(Stage, u64)>>,
    /// How each device's state changed in the view, which is what people see,
    /// and when that got here.
    pub shown: Vec<(DeviceId, DeviceState, u64)>,
    /// The same for deliveries. Progress while sending is left out.
    pub deliveries: Vec<(ClipId, DeviceId, Delivery, u64)>,
    /// From the engine's events. Views can skip a state that didn't last.
    pub states: Vec<(DeviceId, DeviceState, u64)>,
    pub missed: u64,
    pub(super) ended: bool,
}

impl Story {
    pub fn device(&self, name: &str) -> Option<&Device> {
        self.view.as_ref()?.devices.iter().find(|d| d.name == name)
    }
    pub fn is_connected(&self, name: &str) -> bool {
        self.device(name)
            .is_some_and(|d| d.state == DeviceState::Connected)
    }
    pub fn at(&self, clip: ClipId, stage: Stage) -> Option<u64> {
        self.stages
            .get(&clip)?
            .iter()
            .find(|(s, _)| *s == stage)
            .map(|(_, at)| *at)
    }
    /// How many clips from elsewhere were put on the clipboard.
    pub fn writes(&self) -> usize {
        self.stages
            .values()
            .flatten()
            .filter(|(s, _)| *s == Stage::Written)
            .count()
    }
    /// When, from `since`, the device was first shown in a state that matches.
    pub fn shown_since(
        &self,
        id: DeviceId,
        since: u64,
        f: impl Fn(DeviceState) -> bool,
    ) -> Option<u64> {
        let mut of = self
            .shown
            .iter()
            .filter(|(d, _, at)| *d == id && *at >= since);
        of.find(|(_, s, _)| f(*s)).map(|(.., at)| *at)
    }
    /// When the clip was first shown as being on that device.
    pub fn shown_delivered(&self, clip: ClipId, to: DeviceId) -> Option<u64> {
        let has_it = |d: &Delivery| matches!(d, Delivery::Received | Delivery::OnClipboard);
        self.first_delivery(clip, to, has_it)
    }
    pub fn first_delivery(
        &self,
        clip: ClipId,
        to: DeviceId,
        f: impl Fn(&Delivery) -> bool,
    ) -> Option<u64> {
        let mut of = self
            .deliveries
            .iter()
            .filter(|(c, d, ..)| *c == clip && *d == to);
        of.find(|(.., d, _)| f(d)).map(|(.., at)| *at)
    }

    pub(super) fn add(&mut self, reply: Reply) {
        match reply {
            Reply::View(v) => self.see(*v),
            Reply::Event(e) => {
                if let Event::Trace {
                    clip, stage, at_ns, ..
                } = e
                {
                    if stage == Stage::Noticed {
                        self.copies.push((clip, at_ns));
                    }
                    self.stages.entry(clip).or_default().push((stage, at_ns));
                } else if let Event::DeviceState {
                    device,
                    state,
                    at_ns,
                } = e
                {
                    self.states.push((device, state, at_ns));
                }
            }
            Reply::Missed(n) => self.missed += n,
            other => panic!("not part of a stream: {other:?}"),
        }
    }

    fn see(&mut self, v: View) {
        let at = now();
        for d in &v.devices {
            let before = self.shown.iter().rev().find(|(id, ..)| *id == d.id);
            if before.is_none_or(|(_, s, _)| *s != d.state) {
                self.shown.push((d.id, d.state, at));
            }
        }
        if let Some(l) = &v.last {
            for (to, new) in &l.deliveries {
                let of =
                    |(clip, d, ..): &&(ClipId, DeviceId, Delivery, u64)| *clip == l.id && d == to;
                let before = self
                    .deliveries
                    .iter()
                    .rev()
                    .take_while(|(c, ..)| *c == l.id)
                    .find(of);
                let same = |old: &Delivery| {
                    old == new
                        || matches!(
                            (old, new),
                            (Delivery::Sending { .. }, Delivery::Sending { .. })
                        )
                };
                if before.is_none_or(|(_, _, old, _)| !same(old)) {
                    self.deliveries.push((l.id, *to, *new, at));
                }
            }
        }
        self.view = Some(v);
    }
}
