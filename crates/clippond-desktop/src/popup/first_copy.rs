//! The page after pairing, which waits for the first copy.

use super::{Popup, shared::MiddleAndBelow};
use crate::{
    controls::{ButtonKind, Icon, OnPress, Zone, button},
    theme::*,
    words,
};
use clippond_core::api::{Command, Device, Notice, NoticeKind, View};
use gpui::{Context, div, prelude::*};

impl Popup {
    pub(super) fn render_first_copy_page(
        &self,
        d: &Device,
        view: &View,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> MiddleAndBelow {
        // Once is enough, whatever is copied after that.
        let (icon, words) = match self.first_clips.get(&d.id) {
            Some(direction) => ((Icon::Done, theme.good), words::it_works(d, *direction)),
            None => {
                let not_taken = matches!(self.received, Some((from, None)) if from == d.id);
                let words = words::first_clip(d, view, not_taken);
                ((Icon::Waiting, theme.quiet), words)
            }
        };
        // Why something copied here went nowhere.
        let here = |n: &&Notice| {
            matches!(
                n.kind,
                NoticeKind::NotSent { .. } | NoticeKind::ClipboardFailed
            )
        };
        let not_sent = view.notices.iter().filter(here);
        let page = div()
            .flex()
            .flex_col()
            .gap(SPACE_M)
            .children(self.render_problems(view, theme, cx))
            .children(not_sent.map(|n| self.render_notice(n, view, theme, cx)));
        let page = page.when(view.paused, |page| {
            let resume = button(
                self.controls.add("resume", cx),
                "Resume",
                ButtonKind::Normal,
                theme,
            )
            .on_press(cx.listener(|me, _, _, _| me.send(Command::SetPaused { paused: false })));
            let icon = Some((Icon::Warning, theme.waiting));
            let words = "Syncing is paused, so nothing you copy goes anywhere.".into();
            let actions = vec![resume.into_any_element()];
            page.child(Self::render_card("paused", icon, words, actions, theme))
        });
        let page = page
            .child(Self::render_card(
                "first-clip",
                Some(icon),
                words,
                vec![],
                theme,
            ))
            .child(
                div()
                    .rounded(CARD_RADIUS)
                    .bg(theme.fill())
                    .child(self.render_at_login(theme, cx)),
            );
        self.controls.set_zone(Zone::Fixed);
        (page, self.render_done(theme, cx))
    }
}
