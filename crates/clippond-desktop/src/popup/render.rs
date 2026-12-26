//! Puts the page together: the title, what scrolls below it, and what stays at the
//! bottom.

use super::{
    Close, Engine, NextControl, OpenSettings, Page, Popup, PopupEvent, PreviousControl, Quit,
};
use crate::{
    controls::{Icon, Zone, live_text},
    theme::*,
    words::{computer, quoted},
};
use clippond_clipboard::Access;
use clippond_core::{
    api::{PairingOffer, View},
    identity::DeviceId,
};
use gpui::{AnyElement, Context, Role, Window, div, prelude::*, px};
use std::sync::Arc;

impl Popup {
    /// The title, what scrolls below it if the screen is too small, and what stays
    /// in reach at the bottom.
    fn render_page(&self, theme: &Theme, cx: &mut Context<Self>) -> [Option<AnyElement>; 3] {
        let view = match &self.engine {
            Engine::Running { view, .. } => view.clone(),
            Engine::Failed(why) => {
                let title = self.render_title(("Clippond", String::new(), ""), false, theme, cx);
                let words = format!("Clippond can't start. {why}");
                let icon = Some((Icon::Warning, theme.bad));
                let note = Self::render_card("failed", icon, words, vec![], theme);
                return parts(title, note, Some(self.render_quit("Quit", theme, cx)));
            }
            // Nobody sees this one. It has GPUI load the fonts and draw the letters
            // that the first page needs, which takes tens of milliseconds.
            Engine::Starting if !self.shown => Arc::new(rehearsal()),
            Engine::Starting => {
                let title = self.render_title(("Clippond", String::new(), ""), false, theme, cx);
                let words = div().child(live_text("starting", "Starting…", "Starting…"));
                return parts(title, words, None);
            }
        };
        let view = &*view;
        let paired = !view.devices.is_empty();
        let find = |id: &DeviceId| view.devices.iter().find(|d| d.id == *id);
        let name = |id: &DeviceId| find(id).map_or(String::new(), |d| quoted(&d.name));
        let only = |words| (words, String::new(), "");
        let title = match &self.page {
            Page::Home if paired => (only("Clippond"), false),
            Page::Home | Page::Pair => (only("Pair a device"), paired),
            Page::Join(_) => (only(concat!("Pair from this ", computer!())), true),
            Page::OpenedLink(_) => (only("Pair with this device?"), false),
            Page::Paired(id) => (("Paired with ", name(id), ""), false),
            Page::Remove(id) => (("Remove ", name(id), "?"), false),
            Page::Settings => (only("Settings"), true),
        };
        let title = self.render_title(title.0, title.1, theme, cx);
        self.controls.set_zone(Zone::Middle);
        let (middle, below) = match &self.page {
            Page::Home if paired => self.render_devices_page(view, theme, cx),
            Page::Home | Page::Pair => self.render_pairing_page(view, theme, cx),
            Page::Join(target) => self.render_join_page(target.as_ref(), view, theme, cx),
            Page::OpenedLink(link) => self.render_opened_link_page(link, view, theme, cx),
            Page::Paired(id) => match find(id) {
                Some(d) => self.render_first_copy_page(d, view, theme, cx),
                None => (div(), div()),
            },
            Page::Remove(id) => match find(id) {
                Some(d) => self.render_remove_page(d, view, theme, cx),
                None => (div(), div()),
            },
            Page::Settings => self.render_settings_page(view, theme, cx),
        };
        parts(title, middle, Some(below))
    }
}

fn parts(
    title: impl IntoElement,
    middle: gpui::Div,
    below: Option<gpui::Div>,
) -> [Option<AnyElement>; 3] {
    [
        Some(title.into_any_element()),
        Some(middle.into_any_element()),
        below.map(IntoElement::into_any_element),
    ]
}

/// A view that needs the same fonts and letters as the first page.
fn rehearsal() -> View {
    View {
        me: DeviceId([0; 32]),
        name: String::new(),
        paused: false,
        clipboard: Access::Allowed,
        port: Some(0),
        network_refused: false,
        devices: vec![],
        last: None,
        pairing: Some(PairingOffer {
            link: String::new(),
            // Not a code. It has every digit that one can have.
            code: Some("0123456789".into()),
            expires_at_ms: 0,
        }),
        attempt: None,
        nearby: vec![],
        notices: vec![],
    }
}

impl Render for Popup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        self.controls.begin_frame();
        let [title, middle, below] = self.render_page(&theme, cx);
        let me = cx.entity().downgrade();
        div()
            .on_children_prepainted(move |all, window, cx| {
                me.update(cx, |me, cx| me.after_layout(&all, window, cx))
                    .ok();
            })
            .id("popup")
            .role(Role::Group)
            .aria_label("Clippond")
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &NextControl, w, cx| w.focus_next(cx)))
            .on_action(cx.listener(|_, _: &PreviousControl, w, cx| w.focus_prev(cx)))
            .on_action(cx.listener(|me, _: &Close, w, cx| me.close(w, cx)))
            .on_action(cx.listener(|_, _: &Quit, _, cx| cx.emit(PopupEvent::Quit)))
            .on_action(cx.listener(|me, _: &OpenSettings, w, cx| me.go(Page::Settings, w, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.window)
            .rounded(POPUP_RADIUS)
            .font_family(Font::get(cx))
            .text_size(BODY_TEXT)
            .line_height(px(17.))
            .text_color(theme.text)
            .child(
                div()
                    .flex_none()
                    .px(SPACE_L)
                    .pt(SPACE_L)
                    .pb(SPACE_M)
                    .children(title),
            )
            .child(
                div()
                    .id("middle")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.middle_scroll)
                    .child(div().px(SPACE_L).pb(SPACE_L).children(middle)),
            )
            .children(below.map(|below| {
                div().flex_none().px(SPACE_L).pb(SPACE_L).child(
                    div()
                        .pt(SPACE_M)
                        .border_t_1()
                        .border_color(theme.line)
                        .child(below),
                )
            }))
    }
}
