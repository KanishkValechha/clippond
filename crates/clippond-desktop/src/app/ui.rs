//! The icon and the popup while the app runs: opening, closing, and passing on what
//! happens.

use super::{Message, Sender, updates};
use crate::{
    engine_host::{EngineEvent, RunningEngine},
    options::Options,
    platform::{
        icon::{MenuBarEvent, MenuBarIcon, uptime},
        measure,
        window::{Anchor, PopupWindow},
    },
    popup::{self, Backend, Page, PopupEvent, Status},
    system::opens_by_itself,
};
use clippond_core::api::{Command, View};
use gpui::{AsyncApp, FutureExt};
use std::{path::PathBuf, rc::Rc, sync::Arc, time::Duration};
use tokio::sync::watch;

/// How long the popup may wait for the QR code before it opens without one. It
/// takes the engine about a millisecond.
const OFFER_LIMIT: Duration = Duration::from_millis(50);

pub(super) struct Ui {
    icon: Rc<MenuBarIcon>,
    window: PopupWindow,
    running: Option<RunningEngine>,
    shown: bool,
    /// When a click somewhere else closed it.
    lost_focus_at: f64,
    /// What the icon says at the moment.
    status: Status,
    tell: Sender,
}

/// A click on the icon while the popup is open takes the focus away first, which
/// closes it, and arrives here second. It must not open it again.
fn same_click(clicked_at: f64, lost_focus_at: f64) -> bool {
    lost_focus_at >= clicked_at
}

impl Ui {
    pub(super) fn new(icon: Rc<MenuBarIcon>, window: PopupWindow, tell: Sender) -> Self {
        Self {
            icon,
            window,
            running: None,
            shown: false,
            lost_focus_at: 0.,
            status: Default::default(),
            tell,
        }
    }

    pub(super) async fn failed(&mut self, why: String, at_login: bool, cx: &mut AsyncApp) {
        self.window.update(cx, |p, _, cx| p.failed(why, cx));
        self.update_icon(cx);
        if !at_login {
            self.show(self.icon.anchor(), cx).await;
        }
    }

    pub(super) fn quits(&self, cx: &mut AsyncApp) {
        self.window.update(cx, |p, _, cx| p.quits(cx));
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
        self.window.update(cx, |p, _, cx| {
            p.started(backend, by_hand, system, first, cx)
        });
        updates::start(o, &r, &self.window, &self.tell, cx);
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
        let window = self.window.clone();
        cx.spawn(async move |cx| {
            while views.changed().await.is_ok() {
                let view = views.borrow_and_update().clone();
                window.update(cx, |p, window, cx| p.set_view(view, window, cx));
            }
        })
        .detach();
    }

    fn measure_and_quit(&self, file: PathBuf, times: (u32, Duration), cx: &AsyncApp) {
        let (icon, window, tell) = (self.icon.clone(), self.window.clone(), self.tell.clone());
        cx.spawn(async move |cx| {
            measure::run(&icon, &window, times, &file, cx).await;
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
                self.window
                    .update(cx, |p, _, cx| p.clip_delivered(device, direction, cx));
            }
            Message::Engine(EngineEvent::Received(device)) => {
                self.window
                    .update(cx, |p, _, cx| p.clip_received(device, cx));
            }
            Message::Engine(EngineEvent::Show) if !self.shown => {
                self.show(self.icon.anchor(), cx).await
            }
            Message::Engine(EngineEvent::OpenLink(link)) => self.open_link(vec![link], cx).await,
            Message::Links(links) => self.open_link(links, cx).await,
            Message::Changed => {
                self.update_icon(cx);
                if self.shown {
                    self.window.fit(cx);
                }
            }
            Message::Popup(PopupEvent::Close) => self.hide(true, cx),
            Message::LostFocus if self.shown => {
                self.lost_focus_at = uptime();
                self.hide(false, cx);
            }
            // The icon may be somewhere else now.
            Message::Displays => self.hide(true, cx),
            _ => {}
        }
    }

    async fn open_link(&mut self, links: Vec<String>, cx: &mut AsyncApp) {
        // Only one can be asked about.
        let Some(link) = links.into_iter().find(|l| popup::is_link(l)) else {
            return;
        };
        let asks = self
            .window
            .update(cx, |p, window, cx| p.opened_link(link, window, cx));
        if asks.unwrap_or(false) && !self.shown {
            self.show(self.icon.anchor(), cx).await;
        }
    }

    async fn go(&mut self, page: Page, cx: &mut AsyncApp) {
        self.window
            .update(cx, |p, window, cx| p.go(page, window, cx));
        if !self.shown {
            self.show(self.icon.anchor(), cx).await;
        }
    }

    async fn show(&mut self, anchor: Option<Anchor>, cx: &mut AsyncApp) {
        // Without an icon there is no place for it.
        let Some(anchor) = anchor.filter(|_| !self.shown) else {
            return;
        };
        measure::mark("heard of the press");
        self.shown = true;
        self.window.prepare(anchor, cx);
        self.wait_for_offer(cx).await;
        self.window.show(anchor, cx).await;
    }

    /// So that the popup opens with its QR code, if it is about to show one.
    async fn wait_for_offer(&self, cx: &mut AsyncApp) {
        let waits = self.window.update(cx, |p, _, _| p.waits_for_offer());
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
        self.window
            .update(cx, |p, window, cx| p.set_view(view, window, cx));
    }

    /// `at_once` when it still has the keyboard: whatever is typed next belongs to
    /// the app behind it, and would be lost during a fade.
    pub(super) fn hide(&mut self, at_once: bool, cx: &mut AsyncApp) {
        if std::mem::take(&mut self.shown) {
            self.window.hide(at_once, cx);
        }
    }

    fn update_icon(&mut self, cx: &mut AsyncApp) {
        let status = self.window.update(cx, |p, _, cx| p.status(cx));
        if let Some(status) = status
            && status != self.status
        {
            self.icon.update(&status);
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
