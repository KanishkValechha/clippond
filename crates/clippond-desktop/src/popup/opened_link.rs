//! The question that a pairing link from a browser or another app leads to.

use super::{
    Page, Popup,
    shared::{MiddleAndBelow, render_section},
};
use crate::{
    controls::{ButtonKind, Icon, Zone, live_text},
    theme::*,
    words::{computer, quoted, sentence},
};
use clippond_core::{api::View, net::PathAddr, pairing::PairLink};
use gpui::{Context, Role, Task, Window, div, prelude::*};
use std::{net::IpAddr, time::Duration};

/// Before that, a click on "Pair" may have been meant for something else.
const READING_TIME: Duration = Duration::from_secs(1);

impl Popup {
    /// Somebody opened this link in a browser or another app. That may be the doing
    /// of any web page, so it interrupts nothing and only ever asks. True if the
    /// popup should come up.
    pub fn opened_link<'w>(
        &mut self,
        link: String,
        window: impl Into<Option<&'w mut Window>>,
        cx: &mut Context<Self>,
    ) -> bool {
        if link.parse::<PairLink>().is_err() {
            return false;
        }
        let attempt = self.view().is_some_and(|view| view.attempt.is_some());
        let free = match &self.page {
            // What came of "Get last clip" has to be seen first.
            Page::Home if self.fetch.is_some() => false,
            // The code is there to be typed in elsewhere.
            Page::Home => !(self.shown && self.shows_offer()),
            Page::Paired(_) => !self.shown,
            _ => false,
        };
        if free && !attempt {
            self.page = Page::OpenedLink(link);
            self.enter_page(window, cx);
            self.update_offer(cx);
        } else if !matches!(&self.page, Page::OpenedLink(asked) if *asked == link) {
            self.waiting_link = Some(link);
        }
        true
    }

    pub(super) fn wait_until_read(&self, cx: &Context<Self>) -> Task<()> {
        cx.spawn(async move |me, cx| {
            cx.background_executor().timer(READING_TIME).await;
            me.update(cx, |me, cx| {
                me.link_readable = Ok(());
                cx.notify();
            })
            .ok();
        })
    }
}

/// Everywhere a link leads, and what is special about it. What is furthest away
/// comes first, as that is what gives a hostile one away.
fn addresses(link: &PairLink) -> Vec<(String, Option<&'static str>)> {
    let far = |a: &PathAddr| match a.addr.ip().to_canonical() {
        IpAddr::V4(ip) => {
            let vpn = ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64;
            match vpn {
                true => 1,
                false if ip.is_private() || ip.is_loopback() || ip.is_link_local() => 2,
                false => 0,
            }
        }
        IpAddr::V6(ip) => match ip.segments()[0] {
            // Tailscale's own range.
            0xfd7a if ip.segments()[1] == 0x115c => 1,
            _ if ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local() => 2,
            _ => 0,
        },
    };
    let mut all: Vec<_> = link.addrs.iter().map(|a| (far(a), a.addr)).collect();
    all.sort_by_key(|(far, _)| *far);
    let marks = [Some("on the internet"), Some("VPN"), None];
    let all = all.into_iter();
    all.map(|(far, a)| (a.to_string(), marks[far])).collect()
}

// What it looks like.
impl Popup {
    /// What a link leads to, before anything is done with it.
    pub(super) fn render_opened_link_page(
        &self,
        link: &str,
        view: &View,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> MiddleAndBelow {
        let Ok(leads) = link.parse::<PairLink>() else {
            return (div(), self.render_done(theme, cx));
        };
        let known = view.devices.iter().find(|d| d.id == leads.key);
        let nothing_new = match known {
            _ if leads.key == view.me => {
                Some(concat!("That link belongs to this ", computer!(), ".").to_string())
            }
            Some(d) => {
                let name = quoted(&d.name);
                Some(sentence(format!(
                    concat!("This ", computer!(), " and {} are paired already."),
                    name
                )))
            }
            None => None,
        };
        if let Some(words) = nothing_new {
            let page = div().child(live_text("asked", words.clone(), words));
            self.controls.set_zone(Zone::Fixed);
            return (page, self.render_done(theme, cx));
        }
        let words = "Somebody opened a pairing link. Go on only if it comes from a device of \
                     yours. The two will share what you copy.";
        let rows = addresses(&leads).into_iter().enumerate();
        let rows = rows.map(|(i, (address, mark))| {
            let far = mark == Some("on the internet");
            let spoken = match mark {
                Some(mark) => format!("{address}, {mark}"),
                None => address.clone(),
            };
            div()
                .id(("address", i))
                .role(Role::Label)
                .aria_label(spoken.clone())
                .aria_value(spoken)
                .flex()
                .items_center()
                .gap(SPACE_S)
                .px(SPACE_M)
                .py(SPACE_S)
                .when(i > 0, |r| r.border_t_1().border_color(theme.line))
                .when(far, |r| r.child(Icon::Warning.draw(theme.waiting)))
                .child(div().flex_1().min_w_0().truncate().child(address))
                .children(mark.map(|m| div().flex_none().text_color(theme.quiet).child(m)))
        });
        let page = div()
            .flex()
            .flex_col()
            .gap(SPACE_M)
            .child(live_text("asked", words, words))
            .child(render_section("leads-to", "It leads to", theme))
            .child(div().rounded(CARD_RADIUS).bg(theme.fill()).children(rows));
        self.controls.set_zone(Zone::Fixed);
        let link = link.to_string();
        let ready = self.link_readable.is_ok();
        let (words, kind) = match ready {
            true => ("Pair", ButtonKind::Primary),
            false => ("Pair, in a moment", ButtonKind::NotYet),
        };
        let below = self.render_choice(("pair-link", words, kind), theme, cx, move |me, w, cx| {
            if me.link_readable.is_err() {
                return;
            }
            me.go(Page::Join(None), w, cx);
            me.link.update(cx, |f, cx| f.show(&link, cx));
            me.join(cx);
        });
        (page, below)
    }
}
