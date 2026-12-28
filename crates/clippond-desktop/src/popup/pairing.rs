//! Pairing from another device: the QR code, the code, the link, and the
//! computers nearby.

use super::{
    Engine, Page, Popup,
    shared::{MiddleAndBelow, render_section},
};
use crate::{
    controls::{
        ButtonKind, Icon, OnPress, Zone, button, live_text, row_button, text, text_spoken_as,
    },
    qr::Qr,
    theme::*,
    words::{self, Problem, computer, quoted, sentence},
};
use clippond_core::{
    api::{Command, Nearby, View},
    net::PathClass,
    pairing::PairLink,
};
use gpui::{Context, Div, FontWeight, Role, Task, div, prelude::*, px};
use std::{any::Any, sync::Arc, time::Duration};

/// How long a new link is good for. The engine says it exactly a moment later.
const OFFER_LIFETIME_MS: u64 = 120_000;
/// No timer is trusted for longer, as they stop while the Mac sleeps.
const CHECK_EVERY: Duration = Duration::from_secs(5);

/// The pairing window, kept open for a link that was copied.
pub(super) struct LinkHold {
    _hold: Box<dyn Any>,
    /// By the wall clock, which goes on while the Mac sleeps.
    until_ms: u64,
    _ends: Task<()>,
}

/// What is offered to the other device.
pub(super) struct Offer {
    link: String,
    qr: Option<Qr>,
    /// Where this Mac can be reached, to be typed in elsewhere.
    address: Option<String>,
}

impl Popup {
    pub(super) fn shows_offer(&self) -> bool {
        let Some(view) = self.view() else {
            return false;
        };
        self.page == Page::Pair || (self.page == Page::Home && view.devices.is_empty())
    }

    /// The engine offers pairing only while someone can see the code.
    pub(super) fn update_offer(&mut self, cx: &mut Context<Self>) {
        let wanted = self.shown && self.shows_offer();
        if wanted && self.pairing_hold.is_none() {
            self.check_firewall();
        }
        match &self.engine {
            Engine::Running { backend, .. } if wanted => {
                if self.pairing_hold.is_none() {
                    self.pairing_hold = Some(backend.hold_pairing());
                }
            }
            _ => self.pairing_hold = None,
        }
        let link = self
            .view()
            .and_then(|v| v.pairing.as_ref())
            .map(|p| p.link.clone());
        if self.offer.as_ref().map(|o| &o.link) != link.as_ref() {
            // What was copied is no longer good.
            self.link_copied = None;
            self.offer = link.map(|link| Offer {
                qr: Qr::new(&link),
                address: address(&link),
                link,
            });
            if std::mem::take(&mut self.copy_next_link) {
                self.copy_link(cx);
            }
        }
        cx.notify();
    }

    /// The link holds a secret, so it is copied as one: it isn't synced, and
    /// clipboard histories leave it out.
    fn copy_link(&mut self, cx: &mut Context<Self>) {
        let (Engine::Running { by_hand, view, .. }, Some(offer)) = (&self.engine, &self.offer)
        else {
            return;
        };
        let (by_hand, link) = (by_hand.clone(), offer.link.clone());
        let until = view.pairing.as_ref().map_or(0, |p| p.expires_at_ms);
        let copying = cx.background_spawn(async move { by_hand.copy(&link, true).is_ok() });
        cx.spawn(async move |me, cx| {
            let copied = copying.await;
            me.update(cx, |me, cx| {
                me.link_copied = Some(copied);
                match &mut me.link_hold {
                    Some(hold) if copied => hold.until_ms = until,
                    _ => me.link_hold = None,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The one on screen may have only seconds left. A new one has two minutes, and
    /// is there in a moment. The popup may be closed by then, and the link has to be
    /// good all the same, so the window is held from here on.
    fn copy_new_link(&mut self, cx: &mut Context<Self>) {
        let Engine::Running { backend, view, .. } = &self.engine else {
            return;
        };
        let spent = view.pairing.as_ref().is_some_and(|p| p.code.is_none());
        let hold = backend.hold_pairing();
        if !spent {
            // Otherwise holding it has brought a new one already.
            backend.send(Command::StartPairing);
        }
        self.copy_next_link = true;
        let ends = cx.spawn(async move |me, cx| {
            loop {
                cx.background_executor().timer(CHECK_EVERY).await;
                let over = me.update(cx, |me, _| {
                    let now = (me.clock)();
                    let over = me.link_hold.as_ref().is_none_or(|l| l.until_ms <= now);
                    if over {
                        me.link_hold = None;
                    }
                    over
                });
                if over.unwrap_or(true) {
                    return;
                }
            }
        });
        self.link_hold = Some(LinkHold {
            _hold: hold,
            until_ms: (self.clock)() + OFFER_LIFETIME_MS,
            _ends: ends,
        });
    }
}

/// One address is enough to type, and the one on this network comes first.
fn address(link: &str) -> Option<String> {
    let addrs = link.parse::<PairLink>().ok()?.addrs;
    let near = addrs.iter().find(|a| a.class == PathClass::Lan);
    near.or(addrs.first()).map(|a| a.addr.to_string())
}

// What it looks like.
impl Popup {
    pub(super) fn render_pairing_page(
        &self,
        view: &View,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> MiddleAndBelow {
        let page = div()
            .flex()
            .flex_col()
            .gap(SPACE_M)
            .children(self.render_problems(view, theme, cx))
            .children(self.render_firewall(view, theme, cx));
        // Such as that another device has removed this one.
        let notices = view
            .devices
            .is_empty()
            .then(|| self.render_notices(view, theme, cx));
        let page = page
            .children(notices.into_iter().flatten())
            .child(self.render_offer(view, theme, cx));
        // Nobody can be found then, and that is no news about them.
        let refused = Problem::all(view).contains(&Problem::NetworkRefused);
        let page = page.when(!refused, |p| p.child(self.render_nearby(view, theme, cx)));
        self.controls.set_zone(Zone::Fixed);
        let enter = button(
            self.controls.add("enter", cx),
            "Enter a link or code",
            ButtonKind::Normal,
            theme,
        )
        .w_full()
        .on_press(cx.listener(|me, _, w, cx| me.go(Page::Join(None), w, cx)));
        (page, div().child(enter))
    }

    fn render_offer(
        &self,
        view: &View,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let code = view.pairing.as_ref().and_then(|p| p.code.clone());
        let spoken = match &code {
            Some(c) => format!(
                "QR code. Scan it with Clippond on your phone. On a computer, enter {} instead.",
                words::spelled(c)
            ),
            None => "QR code. Scan it with Clippond on your phone.".into(),
        };
        let picture = self.offer.as_ref().and_then(|o| o.qr.as_ref());
        let picture = picture.map(|qr| qr.draw(QR_SIZE));
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(SPACE_M)
            .child(
                div()
                    .id("qr")
                    .role(Role::Image)
                    .aria_label(spoken)
                    .size(px(QR_SIZE))
                    .rounded(CARD_RADIUS)
                    .bg(gpui::white())
                    .children(picture),
            )
            .child(text("scan", "Scan with Clippond on your phone"))
            .child(self.render_code(view, theme, cx))
            .children(
                self.offer
                    .as_ref()
                    .map(|o| self.render_link_by_hand(o, theme, cx)),
            )
    }

    /// The code to type in on a computer, or how to get a new one.
    fn render_code(&self, view: &View, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let code = view.pairing.as_ref().and_then(|p| p.code.clone());
        let spent = view.pairing.is_some() && code.is_none();
        div()
            .flex()
            .flex_col()
            .items_center()
            .w_full()
            .pt(SPACE_M)
            .border_t_1()
            .border_color(theme.line)
            .when_some(code, |d, code| {
                d.child(
                    text("code-caption", "Or enter this code on another computer")
                        .text_size(SMALL_TEXT)
                        .text_color(theme.quiet),
                )
                .child(
                    text_spoken_as("code-shown", words::grouped(&code), words::spelled(&code))
                        .text_size(CODE_TEXT)
                        .line_height(px(38.))
                        .font_weight(FontWeight::MEDIUM)
                        .font_features(gpui::FontFeatures(Arc::new(vec![("tnum".into(), 1)]))),
                )
            })
            .when(spent, |d| {
                let words = "The code was entered wrongly three times.";
                let control = self.controls.add("new-code", cx);
                d.gap(SPACE_S)
                    .child(live_text("code-spent", words, words))
                    .child(
                        button(control, "Show a new code", ButtonKind::Normal, theme).on_press(
                            cx.listener(|me, _, _, cx| {
                                // Holding it anew is what brings a new code.
                                me.pairing_hold = None;
                                me.update_offer(cx);
                            }),
                        ),
                    )
            })
    }

    /// For two computers that don't find each other: the address to type in there,
    /// or the link to send there.
    fn render_link_by_hand(&self, o: &Offer, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let words = match (self.link_copied, &o.address) {
            (Some(true), _) => {
                let words = "Link copied. Paste it on the other computer within two minutes.";
                Some(live_text("copied", words, words).into_any_element())
            }
            (Some(false), _) => {
                let words = "The link couldn't be copied. Try again.";
                Some(live_text("copied", words, words).into_any_element())
            }
            (None, Some(address)) => {
                let words = format!(concat!("This ", computer!(), ": {}"), address);
                Some(text("address", words).truncate().into_any_element())
            }
            (None, None) => None,
        };
        div()
            .flex()
            .items_center()
            .gap(SPACE_M)
            .w_full()
            .text_size(SMALL_TEXT)
            .line_height(px(14.))
            .text_color(theme.quiet)
            .child(div().flex_1().min_w_0().children(words))
            .child(
                button(
                    self.controls.add("copy", cx),
                    "Copy link",
                    ButtonKind::Normal,
                    theme,
                )
                .on_press(cx.listener(|me, _, _, cx| me.copy_new_link(cx))),
            )
    }

    fn render_nearby(
        &self,
        view: &View,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        self.controls.set_zone(Zone::Nearby);
        let row = |n: &Nearby| {
            let target = n.clone();
            let control = self.controls.add(format!("nearby-{}", n.key), cx);
            row_button(
                control,
                sentence(format!("Pair with {}, {}", quoted(&n.name), n.platform)),
                RADIUS,
                theme,
            )
            .items_center()
            .bg(theme.fill())
            .on_press(cx.listener(move |me, _, w, cx| {
                me.go(Page::Join(Some(target.clone())), w, cx);
            }))
            .child(div().flex_1().min_w_0().truncate().child(n.name.clone()))
            .child(
                div()
                    .max_w(px(96.))
                    .truncate()
                    .text_color(theme.quiet)
                    .child(n.platform.clone()),
            )
            .child(Icon::Forward.draw(theme.quiet))
        };
        let rows: Vec<_> = view.nearby.iter().map(row).collect();
        self.controls.set_zone(Zone::Middle);
        div()
            .flex()
            .flex_col()
            .gap(SPACE_S)
            .child(render_section("nearby-title", "Nearby computers", theme))
            .child(match rows.is_empty() {
                true => text("nobody", "None found. Open Clippond on the other computer.")
                    .text_color(theme.quiet)
                    .into_any_element(),
                false => div()
                    .id("nearby")
                    .role(Role::List)
                    .aria_label("Nearby computers")
                    .flex()
                    .flex_col()
                    .gap(SPACE_S)
                    .max_h(MAX_NEARBY)
                    .overflow_y_scroll()
                    .track_scroll(&self.nearby_scroll)
                    .children(rows)
                    .into_any_element(),
            })
    }
}
