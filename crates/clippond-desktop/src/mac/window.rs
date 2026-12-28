//! The popup in its panel: opening, following its content, and closing.

use super::{
    colours,
    fade::{FADE_MS, Fade},
    icon::uptime,
    measure,
    panel::Panel,
};
use crate::popup::Popup;
use gpui::{AppContext, AsyncApp, Context, Window, WindowHandle, px};
use std::{cell::Cell, rc::Rc, time::Duration};

pub use super::panel::Anchor;

/// Its clones are the same window.
#[derive(Clone)]
pub struct PopupWindow {
    popup: WindowHandle<Popup>,
    pub(super) panel: Panel,
    /// Counts the times it opened or closed. Either ends a fade that is under way.
    turns: Rc<Cell<u64>>,
    focus: bool,
    /// Not to be seen, for `--by-accessibility`.
    clear: bool,
    height: Rc<Cell<f64>>,
}

impl PopupWindow {
    pub(super) fn new(popup: WindowHandle<Popup>, panel: Panel, focus: bool, clear: bool) -> Self {
        Self {
            popup,
            panel,
            turns: Rc::default(),
            focus,
            clear,
            height: Rc::default(),
        }
    }

    /// None if the window is gone for good, which happens only while quitting.
    pub fn update<R>(
        &self,
        cx: &mut AsyncApp,
        f: impl FnOnce(&mut Popup, &mut Window, &mut Context<Popup>) -> R,
    ) -> Option<R> {
        self.popup.update(cx, f).ok()
    }

    /// Has the popup get ready. What it is about to show may take a moment to come.
    pub fn prepare(&self, anchor: Anchor, cx: &mut AsyncApp) {
        self.next_turn();
        self.update(cx, |p, window, cx| {
            p.set_max_height(px(anchor.room() as f32));
            p.set_shown(true, window, cx);
        });
    }

    pub async fn show(&self, anchor: Anchor, cx: &mut AsyncApp) {
        self.measure_content(cx);
        measure::mark("laid out");
        // All there at once, as a menu is.
        let alpha = if self.clear { 0. } else { 1. };
        self.panel
            .show(anchor.frame(self.height.get()), alpha, self.focus);
        measure::mark("given to macOS");
        if measure::on() {
            self.update(cx, |_, window, _| measure::draw_again(window, 6));
        }
    }

    /// Follows its content while it is open.
    pub fn fit(&self, cx: &mut AsyncApp) {
        if self.measure_content(cx) {
            self.panel.set_height(self.height.get());
        }
    }

    /// Fades out, unless it has to go `at_once`.
    pub fn hide(&self, at_once: bool, cx: &mut AsyncApp) {
        let turn = self.next_turn();
        if at_once || self.clear || colours::reduce_motion() {
            return self.gone(cx);
        }
        let fade = Fade {
            panel: self.panel.clone(),
            turn,
            turns: self.turns.clone(),
            from: uptime(),
        };
        self.update(cx, |_, window, _| fade.next(window));
        // Not up to the frames, because a covered window gets none.
        let me = self.clone();
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(FADE_MS))
                .await;
            if turn == me.turns.get() {
                me.gone(cx);
            }
        })
        .detach();
    }

    fn next_turn(&self) -> u64 {
        self.turns.set(self.turns.get() + 1);
        self.turns.get()
    }

    fn gone(&self, cx: &mut AsyncApp) {
        self.panel.hide();
        self.update(cx, |p, window, cx| p.set_shown(false, window, cx));
        // Once more, or a screen reader would still find what was in it.
        self.measure_content(cx);
    }

    /// Lays the popup out as it is now. True if its height has changed.
    fn measure_content(&self, cx: &mut AsyncApp) -> bool {
        let _ = cx.update_window(self.popup.into(), |_, window, cx| window.draw(cx).clear(cx));
        let height = self.update(cx, |p, _, _| p.height()).map_or(0., f32::from);
        self.height.replace(height.into()) != f64::from(height)
    }
}
