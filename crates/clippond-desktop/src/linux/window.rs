//! The popup's window. Wayland can't hide one, so it is made anew each time the
//! popup opens, which takes a few milliseconds. The popup itself stays.

use super::{
    icon::uptime,
    look, measure,
    sheet::{self, Sheet},
};
use crate::{
    app::{Message, Sender},
    popup::{Popup, PopupEvent},
};
use gpui::{App, AppContext, AsyncApp, Context, Entity, Window, WindowHandle, WindowId};
use std::{cell::Cell, rc::Rc, time::Duration};

/// Some desktops take the keyboard away and give it back while a window appears.
const SETTLING: f64 = 0.3;

/// Where the popup belongs: always in the upper right corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor;

/// Its clones are the same window.
#[derive(Clone)]
pub struct PopupWindow {
    popup: Entity<Popup>,
    window: Rc<Cell<Option<WindowHandle<Sheet>>>>,
    focus: bool,
    tell: Sender,
}

impl PopupWindow {
    pub(super) fn new(popup: Entity<Popup>, focus: bool, tell: Sender) -> Self {
        Self {
            popup,
            window: Rc::default(),
            focus,
            tell,
        }
    }

    /// The popup gets no window while it is closed. Never None.
    pub fn update<R>(
        &self,
        cx: &mut AsyncApp,
        f: impl FnOnce(&mut Popup, Option<&mut Window>, &mut Context<Popup>) -> R,
    ) -> Option<R> {
        let mut f = Some(f);
        if let Some(window) = self.window.get() {
            let done = window.update(cx, |_, window, cx| {
                let f = f.take()?;
                Some(self.popup.update(cx, |p, cx| f(p, Some(window), cx)))
            });
            if let Ok(done) = done {
                return done;
            }
        }
        // The desktop may have closed it a moment ago.
        let f = f.take()?;
        Some(self.popup.update(cx, |p, cx| f(p, None, cx)))
    }

    /// Has the popup get ready. What it is about to show may take a moment to come.
    pub fn prepare(&self, _: Anchor, cx: &mut AsyncApp) {
        cx.update(look::apply);
        self.update(cx, |p, window, cx| p.set_shown(true, window, cx));
    }

    pub async fn show(&self, _: Anchor, cx: &mut AsyncApp) {
        self.open(false, cx).await;
    }

    /// Draws the popup where nobody can see it, so that the first click finds the
    /// graphics card, the fonts and the shaders ready.
    pub(super) async fn rehearse(&self, cx: &mut AsyncApp) {
        self.open(true, cx).await;
    }

    pub(super) fn end_rehearsal(&self, cx: &mut AsyncApp) {
        if let Some(window) = self.window.take() {
            remove(window, cx);
        }
    }

    async fn open(&self, rehearsal: bool, cx: &mut AsyncApp) {
        let (popup, tell, opened) = (self.popup.clone(), self.tell.clone(), uptime());
        let make = move |window: &mut Window, cx: &mut App| {
            popup.update(cx, |popup, cx| {
                popup.attach(window, cx);
                cx.observe_window_activation(window, move |_, window, cx| {
                    if !window.is_window_active() {
                        close_unless_active(opened + SETTLING, tell.clone(), window, cx);
                    }
                })
                .detach();
                cx.observe_window_appearance(window, |_, _, cx| cx.defer(look::apply))
                    .detach();
            });
            measure::mark_next_frame(window);
            cx.new(|cx| Sheet::new(popup, rehearsal, cx))
        };
        let opening = cx.update(|cx| cx.open_window(sheet::options(rehearsal, self.focus), make));
        let Ok(window) = opening.await else {
            // Or it would count as open, and nothing could open it again.
            let _ = self.tell.send(Message::Popup(PopupEvent::Close));
            return;
        };
        measure::mark("window made");
        self.window.set(Some(window));
    }

    /// The window follows what is in it by itself.
    pub fn fit(&self, _: &mut AsyncApp) {}

    /// Always at once. Desktops that let windows fade away do so with this one too.
    pub fn hide(&self, _: bool, cx: &mut AsyncApp) {
        if let Some(window) = self.window.take() {
            remove(window, cx);
        }
        self.update(cx, |p, window, cx| p.set_shown(false, window, cx));
    }

    /// Whether this is the window that is open now.
    pub(super) fn is(&self, id: WindowId) -> bool {
        self.window.get().is_some_and(|w| w.window_id() == id)
    }
}

/// Now, or once the desktop has settled.
fn close_unless_active(settled: f64, tell: Sender, window: &mut Window, cx: &mut App) {
    let wait = Duration::from_secs_f64((settled - uptime()).max(0.));
    let settling = cx.background_executor().timer(wait);
    let check = window.spawn(cx, async move |cx| {
        settling.await;
        // It fails if the window has gone meanwhile.
        if let Ok(false) = cx.update(|window, _| window.is_window_active()) {
            let _ = tell.send(Message::LostFocus);
        }
    });
    check.detach();
}

fn remove(window: WindowHandle<Sheet>, cx: &mut AsyncApp) {
    let _ = window.update(cx, |_, window, _| window.remove_window());
}
