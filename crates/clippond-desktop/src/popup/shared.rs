//! What several pages draw: the title, a card, and the buttons at the bottom.

use super::{Page, Popup, PopupEvent};
use crate::{
    controls::{ButtonKind, Icon, OnPress, button, heading, icon_button, live_text, text},
    theme::*,
    words::sentence,
};
use gpui::{AnyElement, Context, Div, ElementId, FontWeight, Window, div, prelude::*};

#[cfg(target_os = "macos")]
const SETTINGS_KEYS: &str = "Command+Comma";
#[cfg(not(target_os = "macos"))]
const SETTINGS_KEYS: &str = "Control+Comma";

/// What scrolls if the screen is too small, and what stays in reach below it.
pub(super) type MiddleAndBelow = (Div, Div);

impl Popup {
    pub(super) fn render_title(
        &self,
        // In the middle there may be a name, which can be long.
        (before, name, after): (&'static str, String, &'static str),
        back: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let asks = matches!(
            self.page,
            Page::Settings | Page::Paired(_) | Page::Remove(_) | Page::OpenedLink(_)
        );
        div()
            .flex()
            .items_center()
            .gap(SPACE_XS)
            .h(CONTROL_HEIGHT)
            .when(back, |d| {
                d.child(
                    icon_button(self.controls.add("back", cx), "Back", Icon::Back, theme)
                        .ml(-SPACE_S)
                        .on_press(cx.listener(|me, _, w, cx| {
                            let from_pairing = matches!(me.page, Page::Join(_));
                            me.go(if from_pairing { Page::Pair } else { Page::Home }, w, cx);
                        })),
                )
            })
            .child(
                heading("title", sentence(format!("{before}{name}{after}")))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .child(div().flex_none().child(before))
                    .child(div().min_w_0().truncate().child(name))
                    .child(div().flex_none().child(after)),
            )
            // A question has two answers, and settings is not one of them.
            .when(!asks, |d| {
                let control = self.controls.add("settings", cx);
                d.child(
                    icon_button(control, "Settings", Icon::Settings, theme)
                        .aria_keyshortcuts(SETTINGS_KEYS)
                        .mr(-SPACE_XS)
                        .on_press(cx.listener(|me, _, w, cx| me.go(Page::Settings, w, cx))),
                )
            })
    }

    /// A panel for something the user should know, with what can be done about it.
    pub(super) fn render_card(
        id: impl Into<ElementId>,
        icon: Option<(Icon, gpui::Hsla)>,
        words: String,
        actions: Vec<AnyElement>,
        theme: &Theme,
    ) -> Div {
        div()
            .flex()
            .gap(SPACE_S)
            .p(SPACE_M)
            .rounded(CARD_RADIUS)
            .bg(theme.fill())
            .children(icon.map(|(icon, colour)| icon.draw(colour)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(live_text(id, words.clone(), words))
                    .when(!actions.is_empty(), |d| {
                        d.child(
                            div()
                                .mt(SPACE_M)
                                .flex()
                                .flex_wrap()
                                .gap(SPACE_S)
                                .children(actions),
                        )
                    }),
            )
    }

    pub(super) fn render_quit(
        &self,
        words: &'static str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        div().child(
            button(
                self.controls.add("quit", cx),
                words,
                ButtonKind::Normal,
                theme,
            )
            .w_full()
            .on_press(cx.listener(|_, _, _, cx| cx.emit(PopupEvent::Quit))),
        )
    }

    /// Two buttons side by side: the way back, and the way on.
    pub(super) fn render_choice(
        &self,
        // The ID says what it does, and the number of the page makes it new each
        // time. So a press that began before the page came is none.
        (id, words, kind): (&'static str, &'static str, ButtonKind),
        theme: &Theme,
        cx: &mut Context<Self>,
        go: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Div {
        let page = self.page_number;
        let cancel = button(
            self.controls.add(("cancel", page), cx),
            "Cancel",
            ButtonKind::Normal,
            theme,
        )
        .flex_1()
        .on_press(cx.listener(|me, _, w, cx| me.go(Page::Home, w, cx)));
        let go = button(self.controls.add((id, page), cx), words, kind, theme)
            .flex_1()
            .on_press(cx.listener(move |me, _, w, cx| go(me, w, cx)));
        div().flex().gap(SPACE_S).child(cancel).child(go)
    }

    pub(super) fn render_done(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        div().child(
            button(
                self.controls.add("done", cx),
                "Done",
                ButtonKind::Primary,
                theme,
            )
            .w_full()
            .on_press(cx.listener(|me, _, w, cx| me.go(Page::Home, w, cx))),
        )
    }
}

pub(super) fn render_section(
    id: &'static str,
    words: &'static str,
    theme: &Theme,
) -> impl IntoElement + use<> {
    text(id, words)
        .text_size(SMALL_TEXT)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.quiet)
}
