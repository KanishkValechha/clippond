//! Pairing from this Mac, with a link or with an address and a code.

use super::{Page, Popup, shared::MiddleAndBelow};
use crate::{
    controls::{ButtonKind, Icon, OnPress, Zone, button, live_text, text},
    field::Field,
    theme::*,
    words::{self, Problem, quoted, sentence},
};
use clipsync_core::api::{Command, Nearby, PairingAttempt, View};
use gpui::{Context, Entity, Focusable, SharedString, div, prelude::*};

impl Popup {
    /// Whether something is entered there, or being tried.
    pub(super) fn is_joining(&self, cx: &Context<Self>) -> bool {
        let typed = |f: &Entity<Field>| !f.read(cx).text().trim().is_empty();
        let attempt = self.view().is_some_and(|v| v.attempt.is_some());
        matches!(self.page, Page::Join(_)) && (attempt || typed(&self.link) || typed(&self.code))
    }

    pub(super) fn forget_attempt(&self) {
        if self.view().is_some_and(|v| v.attempt.is_some()) {
            self.send(Command::CancelPairing);
        }
    }

    pub(super) fn join(&mut self, cx: &mut Context<Self>) {
        let Page::Join(target) = &self.page else {
            return;
        };
        let link = self.link.read(cx).text().trim().to_string();
        let digits: String = self
            .code
            .read(cx)
            .text()
            .chars()
            .filter(|c| !matches!(c, ' ' | '-'))
            .collect();
        let is_code = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_digit());
        let command = match target {
            None if is_link(&link) => Ok(Command::PairWithLink { link }),
            None if link.is_empty() => Err("Enter a link or an address first."),
            _ if !is_code => Err("The code is the six digits on the other screen."),
            None => Ok(Command::PairWithCode {
                target: link,
                code: digits,
            }),
            Some(n) => Ok(Command::PairWithCode {
                target: n.key.clone(),
                code: digits,
            }),
        };
        match command {
            Ok(command) => self.send(command),
            Err(why) => self.mistake = Some(why),
        }
        cx.notify();
    }
}

pub fn is_link(text: &str) -> bool {
    text.get(..9)
        .is_some_and(|s| s.eq_ignore_ascii_case("clipsync:"))
}

// What it looks like.
impl Popup {
    pub(super) fn render_join_page(
        &self,
        target: Option<&Nearby>,
        view: &View,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> MiddleAndBelow {
        let by_link = target.is_none() && is_link(self.link.read(cx).text().trim());
        let connecting = view.attempt == Some(PairingAttempt::Connecting);
        let wrong = self.mistake.or(match &view.attempt {
            Some(PairingAttempt::Failed { why }) => Some(words::pairing_error(*why)),
            _ => None,
        });
        let hint: SharedString = match target {
            Some(n) => sentence(format!("Enter the code shown on {}.", quoted(&n.name))).into(),
            None => "Paste the link from the other computer, or enter its address and code.".into(),
        };
        let field = |id: &'static str, field: &Entity<Field>| {
            let control = self
                .controls
                .add_with_focus(id, field.read(cx).focus_handle(cx));
            div()
                .relative()
                .child(field.clone())
                .child(control.mark_bounds())
        };
        let link = target.is_none().then(|| field("link", &self.link));
        let code = (!by_link).then(|| field("code", &self.code));
        // Then it is no wonder that the other one can't be reached.
        let refused = Problem::all(view).contains(&Problem::NetworkRefused);
        let refused = refused.then(|| self.render_problem(Problem::NetworkRefused, theme, cx));
        let page = div()
            .flex()
            .flex_col()
            .gap(SPACE_M)
            .child(text("hint", hint).text_color(theme.quiet))
            .children(link)
            .children(code)
            .children(refused)
            .when_some(wrong, |d, why| {
                let icon = Some((Icon::Warning, theme.bad));
                d.child(Self::render_card("wrong", icon, why.into(), vec![], theme))
            });
        self.controls.set_zone(Zone::Fixed);
        let below = match connecting {
            true => div()
                .flex()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .child(live_text("connecting", "Connecting…", "Connecting…")),
                )
                .child(
                    button(
                        self.controls.add("cancel", cx),
                        "Cancel",
                        ButtonKind::Normal,
                        theme,
                    )
                    .on_press(cx.listener(|me, _, _, cx| {
                        me.forget_attempt();
                        cx.notify();
                    })),
                ),
            false => div().child(
                button(
                    self.controls.add("pair", cx),
                    "Pair",
                    ButtonKind::Primary,
                    theme,
                )
                .w_full()
                .on_press(cx.listener(|me, _, _, cx| me.join(cx))),
            ),
        };
        (page, below)
    }
}
