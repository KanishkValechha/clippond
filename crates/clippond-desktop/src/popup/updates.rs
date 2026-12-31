//! New versions: what there is, and the switches in the settings.

use super::{Popup, PopupEvent};
use crate::{
    controls::{ButtonKind, DISMISS, Icon, OnPress, button, icon_button, live_text, switch},
    theme::*,
    updates::{Doing, Trouble, Updater, holds_a_clip, this_page},
    words,
};
use clippond_core::api::View;
use clippond_update::{News, Offer};
use gpui::{AnyElement, Context, Div, Entity, SharedString, div, prelude::*, px};

impl Popup {
    pub fn use_updates(&mut self, updates: Entity<Updater>, cx: &mut Context<Self>) {
        cx.observe(&updates, |_, _, cx| cx.notify()).detach();
        self.updates = Some(updates);
        cx.notify();
    }

    /// Whether there is a new version to say something about on the icon.
    pub(super) fn offered_version(&self, cx: &Context<Self>) -> Option<String> {
        let updates = self.updates.as_ref()?.read(cx);
        updates.state().offer.map(|o| o.version.to_string())
    }

    pub(super) fn with_updates(
        &self,
        cx: &mut Context<Self>,
        what: impl FnOnce(&mut Updater, &mut Context<Updater>),
    ) {
        if let Some(updates) = &self.updates {
            updates.update(cx, what);
        }
    }

    pub fn quits(&self, cx: &mut Context<Self>) {
        self.with_updates(cx, |u, _| u.quits());
    }

    /// It opens in the browser, so the popup makes room for it.
    fn open_page(&self, page: &str, cx: &mut Context<Self>) {
        if let Some(system) = self.system() {
            system.open_page(page, cx);
            cx.emit(PopupEvent::Close);
        }
    }
}

// What it looks like.
impl Popup {
    /// The one thing that matters most right now, if there is any.
    pub(super) fn render_update(
        &self,
        view: &View,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let updates = self.updates.as_ref()?;
        let now = updates.read(cx);
        let (state, doing) = (now.state(), now.doing());
        // Nobody has to dismiss the last update to learn of the next.
        let old_news = |n: &News| *n == News::Updated && state.offer.is_some();
        let news = now.news().filter(|n| !old_news(n));
        match (doing, news) {
            (Doing::Fetching(percent), _) => {
                let words = words::fetching(percent);
                Some(Self::render_card("update", None, words, vec![], theme))
            }
            (Doing::Ready, _) => Some(self.render_restart(updates, view, theme, cx)),
            (Doing::Failed(why), _) => {
                Some(self.render_failed_update(why, state.offer.as_ref(), theme, cx))
            }
            (_, Some(news)) => Some(self.render_news(news, theme, cx)),
            _ => {
                let offer = state.offer?;
                Some(self.render_offered(updates, &offer, theme, cx))
            }
        }
    }

    fn render_offered(
        &self,
        updates: &Entity<Updater>,
        offer: &Offer,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let now = updates.read(cx);
        let (can_install, with_system) = (now.can_install(), now.comes_with_system());
        let version = offer.version;
        let mut actions = Vec::new();
        if can_install {
            actions.push(
                self.render_action("update-now", "Update", theme, cx, |me, cx| {
                    me.with_updates(cx, |u, cx| u.install(true, cx));
                }),
            );
        }
        let page = offer.page.clone();
        let see = if can_install || with_system {
            "What’s new"
        } else {
            "Download"
        };
        actions.push(
            self.render_action("update-page", see, theme, cx, move |me, cx| {
                me.open_page(&page, cx);
            }),
        );
        actions.push(
            self.render_action("update-skip", "Skip", theme, cx, move |me, cx| {
                me.with_updates(cx, |u, cx| u.skip(version, cx));
            }),
        );
        let words = words::offer(offer, with_system);
        Self::render_card("update", None, words, actions, theme)
    }

    fn render_restart(
        &self,
        updates: &Entity<Updater>,
        view: &View,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let updates = updates.read(cx);
        let asked = updates.is_asked();
        let words = words::restart(asked, updates.needs_restart(), holds_a_clip(view));
        let now = (!asked).then(|| {
            self.render_action("restart", "Restart now", theme, cx, |me, cx| {
                me.with_updates(cx, Updater::restart);
            })
        });
        let actions = now.into_iter().collect();
        Self::render_card("update", None, words, actions, theme)
    }

    fn render_failed_update(
        &self,
        why: Trouble,
        offer: Option<&Offer>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut actions = Vec::new();
        // Neither gets better by itself.
        if !matches!(why, Trouble::Refused | Trouble::Broken) {
            actions.push(
                self.render_action("update-now", "Try again", theme, cx, |me, cx| {
                    me.with_updates(cx, |u, cx| u.install(true, cx));
                }),
            );
        }
        // Nobody should fetch by hand what we have just refused.
        let page = offer.filter(|_| why != Trouble::NotOurs);
        if let Some(page) = page.map(|o| o.page.clone()) {
            actions.push(self.render_action(
                "update-page",
                "Download",
                theme,
                cx,
                move |me, cx| {
                    me.open_page(&page, cx);
                },
            ));
        }
        let icon = Some((Icon::Warning, theme.waiting));
        let words = words::trouble(why).into();
        Self::render_card("update", icon, words, actions, theme)
    }

    fn render_news(&self, news: News, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let see = (news == News::Updated).then(|| {
            self.render_action("update-page", "What’s new", theme, cx, |me, cx| {
                me.with_updates(cx, Updater::dismiss_news);
                me.open_page(&this_page(), cx);
            })
        });
        // The notices of the engine count from one.
        let control = self.controls.add((DISMISS, 0u64), cx);
        let dismiss = icon_button(control, "Dismiss", Icon::Close, theme)
            .size(px(20.))
            .mr(-SPACE_XS)
            .on_press(cx.listener(|me, _, _, cx| me.with_updates(cx, Updater::dismiss_news)));
        let actions = see.into_iter().collect();
        Self::render_card("update", None, words::news(news), actions, theme).child(dismiss)
    }

    fn render_action(
        &self,
        id: &'static str,
        say: &'static str,
        theme: &Theme,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        button(self.controls.add(id, cx), say, ButtonKind::Normal, theme)
            .on_press(cx.listener(move |me, _, _, cx| act(me, cx)))
            .into_any_element()
    }

    /// The part of the settings that is about new versions.
    pub(super) fn render_update_settings(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let updates = self.updates.as_ref()?.read(cx);
        let (state, doing) = (updates.state(), updates.doing());
        let can_install = updates.can_install();
        let looks = state.allowed;
        let small = |id: &'static str, words: String| {
            let words = SharedString::from(words);
            let shown = div().text_size(SMALL_TEXT).text_color(theme.quiet);
            live_text(id, words.clone(), shown.child(words))
        };
        let row = || div().px(SPACE_M).py(SPACE_S);
        let named = |words: &'static str, control: AnyElement| {
            div()
                .flex()
                .items_center()
                .min_h(px(20.))
                .child(div().flex_1().child(words))
                .child(control)
        };
        let line = |d: Div| d.border_t_1().border_color(theme.line);

        const LOOK: &str = "Look for new versions";
        let look = switch(self.controls.add("look", cx), LOOK, looks, theme)
            .on_press(cx.listener(move |me, _, _, cx| {
                me.with_updates(cx, |u, cx| u.allow(!looks, cx));
            }))
            .into_any_element();
        let look = row()
            .child(named(LOOK, look))
            .child(small("look-note", words::WHAT_GITHUB_SEES.into()));

        const BY_ITSELF: &str = "Install by itself";
        let on = state.by_itself;
        let by_itself = (looks && can_install).then(|| {
            let control = self.controls.add("by-itself", cx);
            let switch = switch(control, BY_ITSELF, on, theme)
                .on_press(cx.listener(move |me, _, _, cx| {
                    me.with_updates(cx, |u, cx| u.set_by_itself(!on, cx));
                }))
                .into_any_element();
            line(row()).child(named(BY_ITSELF, switch))
        });

        // Nothing to press while something is under way.
        let check = (!doing.is_work()).then(|| {
            self.render_action("check", "Check now", theme, cx, |me, cx| {
                me.with_updates(cx, |u, cx| u.look(true, cx));
            })
        });
        let checked = words::checked(doing, state.checked_ms, (self.clock)());
        let check = line(row())
            .flex()
            .items_center()
            .gap(SPACE_S)
            .min_h(CONTROL_HEIGHT + SPACE_S * 2.)
            .child(div().flex_1().min_w_0().child(small("checked", checked)))
            .children(check);

        let group = div().rounded(CARD_RADIUS).bg(theme.fill());
        Some(group.child(look).children(by_itself).child(check))
    }
}
