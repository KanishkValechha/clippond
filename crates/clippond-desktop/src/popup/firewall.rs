//! What to do if a firewall on this computer keeps the other device out.

use super::{Engine, Popup};
use crate::{
    controls::{ButtonKind, Icon, OnPress, button, text},
    theme::*,
};
use clippond_core::api::View;
use gpui::{Context, FontWeight, prelude::*};

/// The package brings the profile that gives this a meaning.
const COMMAND: &str = "sudo ufw allow clippond";

impl Popup {
    pub(super) fn check_firewall(&mut self) {
        self.command_copied = None;
        let port = self.view().and_then(|v| v.port);
        self.firewall_lets_in = match (self.system(), port) {
            (Some(system), Some(port)) => system.firewall_lets_in(port),
            _ => Some(true),
        };
    }

    /// It is copied like a secret, as it is of no use on other devices.
    fn copy_command(&mut self, cx: &mut Context<Self>) {
        let Engine::Running { by_hand, .. } = &self.engine else {
            return;
        };
        let by_hand = by_hand.clone();
        let copying = cx.background_spawn(async move { by_hand.copy(COMMAND, true).is_ok() });
        cx.spawn(async move |me, cx| {
            let copied = copying.await;
            me.update(cx, |me, cx| {
                me.command_copied = Some(copied);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn render_firewall(
        &self,
        view: &View,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let shows = match self.firewall_lets_in {
            Some(lets_in) => !lets_in,
            // Whoever is paired has most likely got through.
            None => view.devices.is_empty(),
        };
        let words = match self.command_copied {
            None => {
                "The firewall on this computer may be keeping other devices out. \
                 To let them in, run this in a terminal:"
            }
            Some(true) => "Copied. Paste it in a terminal and press Return:",
            Some(false) => "It couldn't be copied. Type it in a terminal:",
        };
        let command = text("firewall-command", COMMAND)
            .w_full()
            .font_weight(FontWeight::SEMIBOLD);
        shows.then(|| {
            let copy = button(
                self.controls.add("copy-command", cx),
                "Copy command",
                ButtonKind::Normal,
                theme,
            )
            .on_press(cx.listener(|me, _, _, cx| me.copy_command(cx)));
            let actions = vec![command.into_any_element(), copy.into_any_element()];
            let icon = Some((Icon::Warning, theme.waiting));
            Self::render_card("firewall", icon, words.into(), actions, theme)
        })
    }
}
