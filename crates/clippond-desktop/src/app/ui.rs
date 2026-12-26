//! The icon and the popup while the app runs: opening, closing, and passing on what
//! happens.

use super::{Message, Sender, fade::Fade};
use crate::{
    engine_host::{EngineEvent, RunningEngine},
    mac::{
        colours,
        icon::{MenuBarEvent, MenuBarIcon, uptime},
        panel::{Anchor, Panel},
    },
    measure,
    options::Options,
    popup::{self, Backend, Page, Popup, PopupEvent},
    system::opens_by_itself,
    theme::FADE_MS,
};
use clippond_core::api::{Command, View};
use gpui::{AsyncApp, FutureExt, WindowHandle, prelude::*, px};
use std::{cell::Cell, path::PathBuf, rc::Rc, sync::Arc, time::Duration};
use tokio::sync::watch;

/// How long the popup may wait for the QR code before it opens without one. It
/// takes the engine about a millisecond.
const OFFER_LIMIT: Duration = Duration::from_millis(50);

pub(super) struct Ui {
    pub(super) icon: Rc<MenuBarIcon>,
    pub(super) panel: Panel,
    pub(super) popup: WindowHandle<Popup>,
    pub(super) running: Option<RunningEngine>,
    pub(super) shown: bool,
    /// When a click somewhere else closed it.
    pub(super) lost_focus_at: f64,
    pub(super) fades: Rc<Cell<u64>>,
    pub(super) focus: bool,
    /// Not to be seen, for `--by-accessibility`.
    pub(super) clear: bool,
    pub(super) height: f64,
    /// What the icon says at the moment.
    pub(super) status: (bool, String),
    pub(super) tell: Sender,
}

/// A click on the icon while the popup is open takes the focus away first, which
/// closes it, and arrives here second. It must not open it again.
fn same_click(clicked_at: f64, lost_focus_at: f64) -> bool {
    lost_focus_at >= clicked_at
}

impl Ui {
    pub(super) async fn failed(&mut self, why: String, at_login: bool, cx: &mut AsyncApp) {
        let _ = self.popup.update(cx, |p, _, cx| p.failed(why, cx));
        self.update_icon(cx);
        if !at_login {
            self.show(self.icon.anchor(), cx).await;
        }
    }

    pub(super) async fn started(
        &mut self,
        o: &Options,
        at_login: bool,
        r: RunningEngine,
        cx: &mut AsyncApp,
    ) {
        let mut views = r.view();
        let first = views.borrow_and_update().clone();
        let alone = first.devices.is_empty();
        let (backend, by_hand) = (Rc::new(r.clone()), r.by_hand.clone());
        let system = r.system();
        let _ = self.popup.update(cx, |p, _, cx| {
            p.started(backend, by_hand, system, first, cx)
        });
        self.running = Some(r);
        self.follow_views(views, cx);
        self.update_icon(cx);
        if let Some(file) = &o.measure {
            self.measure_and_quit(file.clone(), (o.cycles, o.rest), cx);
        } else if (opens_by_itself(at_login, alone) || o.open) && !o.by_accessibility {
            // Pairing is all there is to do yet. No one should have to find it.
            self.show(self.icon.anchor(), cx).await;
        }
    }

    fn follow_views(&self, mut views: watch::Receiver<Arc<View>>, cx: &AsyncApp) {
        let popup = self.popup;
        cx.spawn(async move |cx| {
            while views.changed().await.is_ok() {
                let view = views.borrow_and_update().clone();
                let _ = popup.update(cx, |p, window, cx| p.set_view(view, window, cx));
            }
        })
        .detach();
    }

    fn measure_and_quit(&self, file: PathBuf, times: (u32, Duration), cx: &AsyncApp) {
        let (icon, panel, tell) = (self.icon.clone(), self.panel.clone(), self.tell.clone());
        cx.spawn(async move |cx| {
            measure::run(&icon, &panel, times, &file, cx).await;
            let _ = tell.send(Message::Popup(PopupEvent::Quit));
        })
        .detach();
    }

    pub(super) async fn take(&mut self, message: Message, cx: &mut AsyncApp) {
        match message {
            Message::MenuBar(MenuBarEvent::Icon { at, anchor }) => {
                if self.shown {
                    self.hide(false, cx);
                } else if !same_click(at, self.lost_focus_at) {
                    self.show(anchor, cx).await;
                }
            }
            Message::MenuBar(MenuBarEvent::Pair) => self.go(Page::Pair, cx).await,
            Message::MenuBar(MenuBarEvent::Settings) => self.go(Page::Settings, cx).await,
            Message::MenuBar(MenuBarEvent::Pause) => {
                if let Some(r) = &self.running {
                    let paused = !r.view().borrow().paused;
                    r.send(Command::SetPaused { paused });
                }
            }
            Message::Engine(EngineEvent::Delivered(device, direction)) => {
                let _ = self
                    .popup
                    .update(cx, |p, _, cx| p.clip_delivered(device, direction, cx));
            }
            Message::Engine(EngineEvent::Received(device)) => {
                let _ = self
                    .popup
                    .update(cx, |p, _, cx| p.clip_received(device, cx));
            }
            Message::Engine(EngineEvent::Show) if !self.shown => {
                self.show(self.icon.anchor(), cx).await
            }
            Message::Links(urls) => {
                // Only one can be asked about.
                if let Some(link) = urls.into_iter().find(|u| popup::is_link(u)) {
                    let asks = self
                        .popup
                        .update(cx, |p, window, cx| p.opened_link(link, window, cx));
                    if asks.unwrap_or(false) && !self.shown {
                        self.show(self.icon.anchor(), cx).await;
                    }
                }
            }
            Message::Changed => {
                self.update_icon(cx);
                if self.shown && self.measure_content(cx) {
                    self.panel.set_height(self.height);
                }
            }
            Message::Popup(PopupEvent::Close) => self.hide(true, cx),
            Message::LostFocus if self.shown => {
                self.lost_focus_at = uptime();
                self.hide(false, cx);
            }
            Message::Faded(turn) if turn == self.fades.get() => self.gone(cx),
            // The icon may be somewhere else now.
            Message::Displays => self.hide(true, cx),
            _ => {}
        }
    }

    async fn go(&mut self, page: Page, cx: &mut AsyncApp) {
        let _ = self
            .popup
            .update(cx, |p, window, cx| p.go(page, window, cx));
        if !self.shown {
            self.show(self.icon.anchor(), cx).await;
        }
    }

    async fn show(&mut self, anchor: Option<Anchor>, cx: &mut AsyncApp) {
        // Without an icon there is no place for it.
        let Some(anchor) = anchor else { return };
        measure::mark("heard of the press");
        self.shown = true;
        // Ends a fade that is under way.
        self.fades.set(self.fades.get() + 1);
        let _ = self.popup.update(cx, |p, window, cx| {
            p.set_max_height(px(anchor.room() as f32));
            p.set_shown(true, window, cx);
        });
        self.wait_for_offer(cx).await;
        self.measure_content(cx);
        measure::mark("laid out");
        // All there at once, as a menu is.
        let alpha = if self.clear { 0. } else { 1. };
        self.panel
            .show(anchor.frame(self.height), alpha, self.focus);
        measure::mark("given to macOS");
        if measure::on() {
            let _ = self
                .popup
                .update(cx, |_, window, _| measure::draw_again(window, 6));
        }
    }

    /// So that the popup opens with its QR code, if it is about to show one.
    async fn wait_for_offer(&self, cx: &mut AsyncApp) {
        let waits = self.popup.read_with(cx, |p, _| p.waits_for_offer());
        let Some(r) = self.running.as_ref().filter(|_| waits.unwrap_or(false)) else {
            return;
        };
        let mut views = r.view();
        let offered = views.wait_for(|v| v.pairing.is_some());
        let executor = cx.background_executor().clone();
        let view = match offered.with_timeout(OFFER_LIMIT, &executor).await {
            Ok(Ok(view)) => view.clone(),
            _ => return,
        };
        let _ = self
            .popup
            .update(cx, |p, window, cx| p.set_view(view, window, cx));
    }

    /// `at_once` when it still has the keyboard: whatever is typed next belongs to
    /// the app behind it, and would be lost during the fade.
    pub(super) fn hide(&mut self, at_once: bool, cx: &mut AsyncApp) {
        if !self.shown {
            return;
        }
        self.shown = false;
        let turn = self.fades.get() + 1;
        self.fades.set(turn);
        if at_once || self.clear || colours::reduce_motion() {
            return self.gone(cx);
        }
        let fade = Fade {
            panel: self.panel.clone(),
            turn,
            turns: self.fades.clone(),
            from: uptime(),
        };
        let _ = self.popup.update(cx, |_, window, _| fade.next(window));
        // Not up to the frames, because a covered window gets none.
        let tell = self.tell.clone();
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(FADE_MS))
                .await;
            let _ = tell.send(Message::Faded(turn));
        })
        .detach();
    }

    fn gone(&mut self, cx: &mut AsyncApp) {
        self.panel.hide();
        let _ = self
            .popup
            .update(cx, |p, window, cx| p.set_shown(false, window, cx));
        // Once more, or a screen reader would still find what was in it.
        self.measure_content(cx);
    }

    /// Lays the popup out as it is now. True if its height has changed.
    fn measure_content(&mut self, cx: &mut AsyncApp) -> bool {
        let _ = cx.update_window(self.popup.into(), |_, window, cx| window.draw(cx).clear(cx));
        let height = self
            .popup
            .read_with(cx, |p, _| p.height())
            .map_or(0., f32::from);
        std::mem::replace(&mut self.height, height.into()) != f64::from(height)
    }

    fn update_icon(&mut self, cx: &mut AsyncApp) {
        let status = self.popup.read_with(cx, |p, _| p.status());
        if let Ok(status) = status
            && status != self.status
        {
            self.icon.update(status.0, &status.1);
            self.status = status;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_click_that_closed_it_does_not_open_it() {
        assert!(same_click(100.0, 100.02));
        // Closed by a click elsewhere, and then the icon.
        assert!(!same_click(100.5, 100.02));
        assert!(!same_click(100.5, 0.));
    }
}
