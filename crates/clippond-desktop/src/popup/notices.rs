//! Notices from the engine, and problems with this Mac and how to end them.

use super::{Page, Popup};
use crate::{
    controls::{ButtonKind, DISMISS, Icon, OnPress, button, icon_button},
    system::SettingsPage,
    theme::*,
    words::{self, Problem, quoted, sentence},
};
use clippond_core::api::{Command, Notice, NoticeKind, View};
use gpui::{AnyElement, Context, prelude::*, px};
use std::time::Duration;

/// How long the user may take in System Settings.
const ACCESS_LIMIT: Duration = Duration::from_secs(300);

impl Popup {
    /// Notices of what the user has just done or sees on this page already, and of
    /// devices that have gone since.
    pub(super) fn dismiss_seen_notices(&self, view: &View) {
        for n in &view.notices {
            let known = match &n.kind {
                NoticeKind::DeviceRemoved { by: None, .. } => true,
                // It stands for others as well, and those may still be here.
                NoticeKind::DeviceAdded { .. } if n.others > 0 => false,
                NoticeKind::DeviceAdded { device, .. } => {
                    let here = view.devices.iter().any(|d| d.id == *device);
                    !here || matches!(&self.page, Page::Paired(id) if id == device)
                }
                _ => false,
            };
            if known {
                self.send(Command::DismissNotice { id: n.id });
            }
        }
    }

    fn open_settings(&self, page: SettingsPage) {
        if let Some(system) = self.system() {
            system.open_settings(page);
        }
    }

    /// macOS lists an app only once it has asked for it. The popup closes as soon as
    /// System Settings comes up, so it goes on looking without it.
    fn allow_clipboard(&mut self, cx: &mut Context<Self>) {
        let Some(system) = self.system().cloned() else {
            return;
        };
        system.watch_clipboard(true);
        system.ask_for_clipboard();
        system.open_settings(SettingsPage::Clipboard);
        self.waiting_for_access = Some(cx.spawn(async move |me, cx| {
            cx.background_executor().timer(ACCESS_LIMIT).await;
            me.update(cx, |me, _| me.stop_waiting_for_access()).ok();
        }));
        cx.notify();
    }

    pub(super) fn stop_waiting_for_access(&mut self) {
        if self.waiting_for_access.take().is_some()
            && let Some(system) = self.system()
        {
            system.watch_clipboard(false);
        }
    }
}

// What it looks like.
impl Popup {
    /// Opens a page of System Settings.
    pub(super) fn render_settings_button(
        &self,
        id: &'static str,
        page: SettingsPage,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        button(
            self.controls.add(id, cx),
            "Open Settings",
            ButtonKind::Normal,
            theme,
        )
        .on_press(cx.listener(move |me, _, _, _| me.open_settings(page)))
        .into_any_element()
    }

    pub(super) fn render_problem(
        &self,
        what: Problem,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut words = what.words();
        let actions = match what {
            // Only macOS has a page for it.
            Problem::NetworkRefused if cfg!(target_os = "macos") => {
                vec![self.render_settings_button(
                    "fix-network",
                    SettingsPage::LocalNetwork,
                    theme,
                    cx,
                )]
            }
            Problem::NoAccess if self.waiting_for_access.is_some() => {
                words = "Choose “Always Allow” for Clippond in System Settings. \
                         This goes away by itself.";
                vec![self.render_settings_button("fix-again", SettingsPage::Clipboard, theme, cx)]
            }
            Problem::NoAccess => vec![
                button(
                    self.controls.add("fix-access", cx),
                    "Allow…",
                    ButtonKind::Normal,
                    theme,
                )
                .on_press(cx.listener(|me, _, _, cx| me.allow_clipboard(cx)))
                .into_any_element(),
            ],
            Problem::NetworkRefused | Problem::NoPort | Problem::NoClipboard => vec![],
        };
        let icon = Some((Icon::Warning, theme.waiting));
        Self::render_card(what.id(), icon, words.into(), actions, theme)
    }

    pub(super) fn render_problems(
        &self,
        view: &View,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::Div> {
        let all = Problem::all(view).into_iter();
        all.map(|what| self.render_problem(what, theme, cx))
            .collect()
    }

    pub(super) fn render_notice(
        &self,
        n: &Notice,
        view: &View,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let id = n.id;
        let mut actions = Vec::new();
        if let NoticeKind::DeviceAdded { device, .. } = n.kind
            // It couldn't take back the others.
            && n.others == 0
            && view.devices.iter().any(|d| d.id == device)
        {
            let undo = button(
                self.controls.add(("undo", id), cx),
                "Undo",
                ButtonKind::Normal,
                theme,
            )
            .on_press(cx.listener(move |me, _, _, _| {
                me.send(Command::RemoveDevice {
                    device,
                    and_introduced: false,
                });
                me.send(Command::DismissNotice { id });
            }));
            actions.push(undo.into_any_element());
        }
        if let NoticeKind::DeviceAdded {
            by_id: Some(by), ..
        }
        | NoticeKind::DeviceRemoved {
            by_id: Some(by), ..
        } = &n.kind
            && let Some(by) = view.devices.iter().find(|d| d.id == *by)
        {
            let who = by.id;
            let remove = button(
                self.controls.add(("remove-by", id), cx),
                sentence(format!("Remove {}…", quoted(&by.name))),
                ButtonKind::Normal,
                theme,
            )
            .on_press(cx.listener(move |me, _, w, cx| me.ask_to_remove(who, true, w, cx)));
            actions.push(remove.into_any_element());
        }
        let dismiss = icon_button(
            self.controls.add((DISMISS, id), cx),
            "Dismiss",
            Icon::Close,
            theme,
        )
        .size(px(20.))
        .mr(-SPACE_XS)
        .on_press(cx.listener(move |me, _, _, _| me.send(Command::DismissNotice { id })));
        Self::render_card(("notice", id), None, words::notice(n), actions, theme).child(dismiss)
    }

    pub(super) fn render_notices(
        &self,
        view: &View,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::Div> {
        // What the user removed here has gone from the list, which says enough.
        let own = |n: &&Notice| matches!(n.kind, NoticeKind::DeviceRemoved { by: None, .. });
        let others = view.notices.iter().filter(|n| !own(n));
        others
            .map(|n| self.render_notice(n, view, theme, cx))
            .collect()
    }
}
