//! The question before a device is removed.

use super::{Page, Popup, shared::MiddleAndBelow};
use crate::{
    controls::{ButtonKind, OnPress, Zone, live_text, switch, text},
    theme::*,
    words::{self, sentence},
};
use clippond_core::{
    api::{Command, Device, View},
    identity::DeviceId,
};
use gpui::{Context, Window, div, prelude::*};

impl Popup {
    /// `with_others` when it is about what the device has added.
    pub(super) fn ask_to_remove(
        &mut self,
        device: DeviceId,
        with_others: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go(Page::Remove(device), window, cx);
        self.and_introduced = with_others;
    }

    fn remove(&mut self, device: DeviceId, window: &mut Window, cx: &mut Context<Self>) {
        self.send(Command::RemoveDevice {
            device,
            and_introduced: self.and_introduced,
        });
        self.go(Page::Home, window, cx);
    }
}

// What it looks like.
impl Popup {
    pub(super) fn render_remove_page(
        &self,
        d: &Device,
        view: &View,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> MiddleAndBelow {
        let id = d.id;
        let added = view.devices.iter().filter(|o| d.introduced.contains(&o.id));
        let added: Vec<_> = added.map(|o| o.name.as_str()).collect();
        let and_introduced = self.and_introduced;
        let more = (!added.is_empty()).then(|| {
            let names = words::names(&added);
            let plain = names.trim_start_matches('\u{200e}');
            let label = sentence(format!("Also remove {plain}"));
            let control = self.controls.add("introduced", cx);
            let switch = switch(control, label, and_introduced, theme).on_press(cx.listener(
                |me, _, _, cx| {
                    me.and_introduced = !me.and_introduced;
                    cx.notify();
                },
            ));
            let what = div()
                .flex_1()
                .min_w_0()
                .child("Also remove what it added")
                .child(
                    div()
                        .text_size(SMALL_TEXT)
                        .text_color(theme.quiet)
                        .child(names),
                );
            div()
                .flex()
                .items_center()
                .gap(SPACE_M)
                .px(SPACE_M)
                .py(SPACE_S)
                .rounded(CARD_RADIUS)
                .bg(theme.fill())
                .child(what)
                .child(switch)
        });
        // They still trust it, and tell each other whom they trust.
        let back = (more.is_some() && !and_introduced).then(|| {
            let words = "What it added stays, and can bring it back.";
            live_text(
                "comes-back",
                words,
                div().text_color(theme.quiet).child(words),
            )
        });
        let page = div()
            .flex()
            .flex_col()
            .gap(SPACE_M)
            .child(text(
                "remove-why",
                "It stops syncing with all your devices. To use it again, pair it again.",
            ))
            .children(more)
            .children(back);
        self.controls.set_zone(Zone::Fixed);
        let below = self.render_choice(
            ("remove-now", "Remove", ButtonKind::Danger),
            theme,
            cx,
            move |me, w, cx| {
                me.remove(id, w, cx);
            },
        );
        (page, below)
    }
}
