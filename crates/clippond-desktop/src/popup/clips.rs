//! Clips that came or went, and what came of "Get last clip".

use super::Popup;
use crate::words::{Direction, computer};
use clippond_clipboard::ClipId;
use clippond_core::{
    api::{Command, DeviceState, View},
    identity::DeviceId,
};
use gpui::{Context, Task};
use std::time::Duration;

/// The clipboard has taken a clip by then, or it never does. The engine tells only
/// the other device when it fails.
const CLIPBOARD_LIMIT: Duration = Duration::from_secs(4);
/// Even a large image is here by then.
const FETCH_LIMIT: Duration = Duration::from_secs(30);

/// What came of "Get last clip".
pub(super) enum Fetch {
    /// Gives up after a while.
    Pending {
        _limit: Task<()>,
        /// What was here when it was asked for.
        before: Option<ClipId>,
    },
    Arrived,
    Failed(&'static str),
}

impl Popup {
    /// The engine is certain of this.
    pub fn clip_delivered(
        &mut self,
        device: DeviceId,
        direction: Direction,
        cx: &mut Context<Self>,
    ) {
        self.first_clips.entry(device).or_insert(direction);
        if direction == Direction::Incoming {
            // Also after it had been given up, as the engine tries again.
            self.received.take_if(|(from, _)| *from == device);
            if let Some((_, fetch)) = self.fetch.as_mut().filter(|(from, _)| *from == device) {
                *fetch = Fetch::Arrived;
            }
        }
        cx.notify();
    }

    /// A clip from there is complete, which doesn't mean that anybody can paste it.
    pub fn clip_received(&mut self, device: DeviceId, cx: &mut Context<Self>) {
        let came_ms = (self.clock)();
        let limit = cx.spawn(async move |me, cx| {
            cx.background_executor().timer(CLIPBOARD_LIMIT).await;
            me.update(cx, |me, cx| {
                let last = me.view().and_then(|v| v.last.as_ref());
                // Then the user has copied something, and that was to win.
                let newer = last.is_some_and(|c| c.from.is_none() && c.at_ms > came_ms);
                me.received = (!newer).then_some((device, None));
                if let Some((from, fetch @ Fetch::Pending { .. })) = &mut me.fetch
                    && *from == device
                {
                    *fetch = Fetch::Failed(match newer {
                        true => "Something newer was copied here.",
                        false => "It came, but the clipboard here didn't take it. Try again.",
                    });
                }
                cx.notify();
            })
            .ok();
        });
        self.received = Some((device, Some(limit)));
    }

    pub(super) fn get_last_clip(&mut self, device: DeviceId, cx: &mut Context<Self>) {
        self.send(Command::GetLastClip { device });
        let limit = cx.spawn(async move |me, cx| {
            cx.background_executor().timer(FETCH_LIMIT).await;
            me.update(cx, |me, cx| {
                me.fetch = Some((device, Fetch::Failed("It didn't come. Try again.")));
                cx.notify();
            })
            .ok();
        });
        let before = self.view().and_then(|v| v.last.as_ref()).map(|c| c.id);
        let pending = Fetch::Pending {
            _limit: limit,
            before,
        };
        self.fetch = Some((device, pending));
        cx.notify();
    }

    /// Whether what was asked for can still come.
    pub(super) fn update_fetch(&mut self, view: &View) {
        let Some((device, fetch)) = &mut self.fetch else {
            return;
        };
        let Fetch::Pending { before, .. } = fetch else {
            return;
        };
        // It had the same, which then needn't be sent, or the user copied something.
        let last = view.last.as_ref();
        let other = last.is_some_and(|c| Some(c.id) != *before && c.from != Some(*device));
        let device = view.devices.iter().find(|d| d.id == *device);
        *fetch = match device {
            _ if view.paused => Fetch::Failed("It can't come while syncing is paused."),
            Some(d) if d.paused => Fetch::Failed("That device is paused."),
            Some(d) if !matches!(d.state, DeviceState::Connected | DeviceState::Checking) => {
                Fetch::Failed("The connection was lost. Try again later.")
            }
            _ if other => Fetch::Failed(concat!(
                "This ",
                computer!(),
                " has it already, or something newer."
            )),
            _ => return,
        };
    }
}
