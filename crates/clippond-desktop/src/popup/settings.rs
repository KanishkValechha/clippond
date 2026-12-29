//! The settings.

use super::{
    NAME_LABEL, Page, Popup, PopupEvent,
    shared::{MiddleAndBelow, render_section},
};
use crate::{
    controls::{ButtonKind, OnPress, Zone, button, live_text, switch},
    system::{AtLogin, SettingsPage},
    theme::*,
};
use clippond_core::api::{Command, View};
use gpui::{Context, Focusable, Role, div, prelude::*, px};

impl Popup {
    /// An empty name goes back to the computer's own.
    pub(super) fn save_name(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.view().filter(|_| self.page == Page::Settings) else {
            return;
        };
        let name = self.name.read(cx).text().trim().to_string();
        if name != view.name {
            let name = Some(name).filter(|n| !n.is_empty());
            self.send(Command::SetName { name });
        }
    }

    fn set_at_login(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(system) = self.system().cloned() else {
            return;
        };
        self.login_error = system.set_at_login(on).err();
        self.at_login = system.at_login();
        cx.notify();
    }

    /// They open in another app, so the popup makes room for it.
    fn open_licences(&self, cx: &mut Context<Self>) {
        if let (Some(system), Some(file)) = (self.system(), &self.licences) {
            system.open(file, cx);
            cx.emit(PopupEvent::Close);
        }
    }
}

// What it looks like.
impl Popup {
    /// A switch with its name, and with what macOS still wants for it.
    pub(super) fn render_at_login(&self, theme: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let on = matches!(self.at_login, AtLogin::On | AtLogin::NeedsApproval);
        let blocked = matches!(self.at_login, AtLogin::Unavailable(_));
        let more = match (self.login_error, self.at_login) {
            (Some(why), _) | (None, AtLogin::Unavailable(why)) => Some(why),
            (None, AtLogin::NeedsApproval) => Some("macOS wants you to allow it first."),
            _ => None,
        };
        let words = "Open at login";
        let switch = (!blocked).then(|| {
            switch(self.controls.add("at-login", cx), words, on, theme)
                .on_press(cx.listener(move |me, _, _, cx| me.set_at_login(!on, cx)))
        });
        let approve = (self.at_login == AtLogin::NeedsApproval)
            .then(|| self.render_settings_button("approve", SettingsPage::LoginItems, theme, cx));
        div()
            .px(SPACE_M)
            .py(SPACE_S)
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_h(px(20.))
                    .child(div().flex_1().child(words))
                    .children(switch),
            )
            .when_some(more, |d, more| {
                let shown = div()
                    .text_size(SMALL_TEXT)
                    .text_color(theme.quiet)
                    .child(more);
                d.child(live_text("login-note", more, shown))
            })
            .children(approve.map(|b| div().mt(SPACE_S).flex().child(b)))
    }

    fn render_licences(&self, theme: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let id = self.controls.add("licences", cx);
        let show = button(id, "Show", ButtonKind::Normal, theme)
            .aria_label("Show the licences")
            .on_press(cx.listener(|me, _, _, cx| me.open_licences(cx)));
        div()
            .flex()
            .items_center()
            .px(SPACE_M)
            .py(SPACE_S)
            .border_t_1()
            .border_color(theme.line)
            .child(div().flex_1().child("Licences"))
            .child(show)
    }

    pub(super) fn render_settings_page(
        &self,
        view: &View,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> MiddleAndBelow {
        let control = self
            .controls
            .add_with_focus("name", self.name.read(cx).focus_handle(cx));
        let name = div()
            .relative()
            .child(self.name.clone())
            .child(control.mark_bounds());
        let at_login = self.render_at_login(theme, cx);
        let port = view.port.map_or("none".into(), |p| p.to_string());
        let rows = [
            ("port", "Port", port),
            ("version", "Version", env!("CARGO_PKG_VERSION").into()),
        ];
        let rows = rows.into_iter().map(|(id, what, value)| {
            div()
                .id(id)
                .role(Role::Label)
                .aria_label(format!("{what}: {value}"))
                .aria_value(format!("{what}: {value}"))
                .flex()
                .gap(SPACE_M)
                .px(SPACE_M)
                .py(SPACE_S)
                .border_t_1()
                .border_color(theme.line)
                .child(what)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_right()
                        .text_color(theme.quiet)
                        .child(value),
                )
        });
        // Here as well, for whoever has just pressed "Check now".
        let update = self.render_update(view, theme, cx);
        let updates = self.render_update_settings(theme, cx);
        let licences = self.licences.is_some();
        let licences = licences.then(|| self.render_licences(theme, cx));
        let page = div()
            .flex()
            .flex_col()
            .gap(SPACE_L)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(SPACE_XS)
                    .child(render_section("name-title", NAME_LABEL, theme))
                    .child(name),
            )
            .child(
                div()
                    .rounded(CARD_RADIUS)
                    .bg(theme.fill())
                    .child(at_login)
                    .children(rows)
                    .children(licences),
            )
            .children(update)
            .children(updates);
        self.controls.set_zone(Zone::Fixed);
        (page, self.render_quit("Quit Clippond", theme, cx))
    }
}
