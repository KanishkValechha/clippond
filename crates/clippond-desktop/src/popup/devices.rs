//! The list of devices, and what was copied last.

use super::{
    NextDevice, Page, Popup, PreviousDevice,
    clips::Fetch,
    shared::{MiddleAndBelow, render_section},
};
use crate::{
    controls::{
        ButtonKind, Control, Icon, OnPress, Zone, button, live_text, row_button, state_icon,
        switch, text,
    },
    theme::*,
    words::{self, quoted, sentence},
};
use clippond_core::{
    api::{Command, Device, DeviceState, LastClip, View},
    identity::DeviceId,
};
use gpui::{Context, Div, ElementId, FontWeight, Role, Window, div, prelude::*, px};

impl Popup {
    /// Moves the focus from one row to the next, as the arrows do.
    fn move_row(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.view() else { return };
        let ids: Vec<_> = view.devices.iter().map(|d| d.id).collect();
        let focused = window.focused(cx);
        let at = ids
            .iter()
            .position(|id| focused.is_some() && self.controls.find(&row_id(*id)) == focused);
        let Some(at) = at else { return };
        let to = ids[at.saturating_add_signed(by).min(ids.len() - 1)];
        self.tab_row = Some(to);
        if let Some(focus) = self.controls.find(&row_id(to)) {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    /// Shows the details of a device, or puts them away.
    fn toggle_row(&mut self, id: DeviceId, cx: &mut Context<Self>) {
        self.tab_row = Some(id);
        self.expanded = (self.expanded != Some(id)).then_some(id);
        // Whoever closes the row has read how it went.
        self.fetch
            .take_if(|(_, f)| !matches!(f, Fetch::Pending { .. }));
        // It has grown, perhaps beyond what is in sight.
        self.revealed = None;
        cx.notify();
    }
}

fn row_id(id: DeviceId) -> ElementId {
    ElementId::Name(id.to_text().into())
}

// What it looks like.
impl Popup {
    pub(super) fn render_devices_page(
        &self,
        view: &View,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> MiddleAndBelow {
        let problems = self.render_problems(view, theme, cx);
        let notices = self.render_notices(view, theme, cx);
        let update = self.render_update(view, theme, cx);
        let summary = words::summary(view);
        let page = div()
            .flex()
            .flex_col()
            .gap(SPACE_L)
            .child(live_text(
                "summary",
                summary.clone(),
                div().text_color(theme.quiet).child(summary),
            ))
            .children(notices)
            .children(update)
            .child(self.render_devices(view, theme, cx))
            .children(view.last.as_ref().map(|c| self.render_last(c, view, theme)));
        let page = div()
            .flex()
            .flex_col()
            .gap(SPACE_M)
            .children(problems)
            .child(page);
        self.controls.set_zone(Zone::Fixed);
        (page, self.render_below_devices(view, theme, cx))
    }

    fn render_devices(
        &self,
        view: &View,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let all = view.devices.iter();
        let rows: Vec<_> = all
            .map(|d| self.render_device(d, view, theme, cx))
            .collect();
        div()
            .id("devices")
            .role(Role::List)
            .aria_label("Devices")
            .key_context("Devices")
            .on_action(cx.listener(|me, _: &NextDevice, w, cx| me.move_row(1, w, cx)))
            .on_action(cx.listener(|me, _: &PreviousDevice, w, cx| me.move_row(-1, w, cx)))
            .rounded(CARD_RADIUS)
            .bg(theme.fill())
            .children(rows)
    }

    /// The row of a device, and its details below it if they show.
    fn render_device(&self, d: &Device, view: &View, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let id = d.id;
        let all = &view.devices;
        // Where the arrows were last, or else the first one.
        let stop = self.tab_row.filter(|r| all.iter().any(|d| d.id == *r));
        let control = self.controls.add(row_id(id), cx);
        let control = control.tab_stop(id == stop.unwrap_or(all[0].id));
        let bounds = control.mark_bounds();
        let expanded = self.expanded == Some(id);
        let row = self.render_row(control, d, expanded, theme, cx);
        let details = expanded.then(|| self.render_details(d, view, theme, cx));
        div()
            .relative()
            .when(id != all[0].id, |r| r.border_t_1().border_color(theme.line))
            .child(row)
            .children(details)
            // All of it should be in sight, and not only the row.
            .child(bounds)
    }

    fn render_row(
        &self,
        control: Control,
        d: &Device,
        expanded: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = d.id;
        let line = words::device_line(d, (self.clock)());
        let state = words::state(d.state);
        let label = sentence(format!("{}, {state}. {line}", quoted(&d.name)));
        let arrow = if expanded { Icon::Down } else { Icon::Forward };
        let first_line = div()
            .flex()
            .gap(SPACE_S)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(d.name.clone()),
            )
            .child(div().flex_none().text_color(theme.quiet).child(state))
            .child(arrow.draw(theme.quiet));
        let second_line = div()
            .truncate()
            .text_size(SMALL_TEXT)
            .text_color(theme.quiet)
            .child(line);
        row_button(control, label, CARD_RADIUS, theme)
            .aria_expanded(expanded)
            .on_press(cx.listener(move |me, _, _, cx| me.toggle_row(id, cx)))
            .child(div().pt(px(3.)).child(state_icon(d.state, theme)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(first_line)
                    .child(second_line),
            )
    }

    fn render_details(
        &self,
        d: &Device,
        view: &View,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = d.id;
        let fetch = self.fetch.as_ref().filter(|(of, _)| *of == id);
        let fetch = fetch.map(|(_, f)| f);
        let coming = matches!(fetch, Some(Fetch::Pending { .. }));
        // Neither of the two may be paused, or nothing comes.
        let can_get = d.has_older_clip
            && d.state == DeviceState::Connected
            && !view.paused
            && !d.paused
            && !coming;
        let get = can_get.then(|| {
            let control = self.controls.add(format!("{}-get", id.to_text()), cx);
            button(control, "Get last clip", ButtonKind::Normal, theme)
                .on_press(cx.listener(move |me, _, _, cx| me.get_last_clip(id, cx)))
        });
        let control = self.controls.add(format!("{}-remove", id.to_text()), cx);
        let remove = button(control, "Remove…", ButtonKind::Normal, theme)
            .on_press(cx.listener(move |me, _, w, cx| me.ask_to_remove(id, false, w, cx)));
        let fetched = fetch.map(|f| match f {
            Fetch::Pending { .. } => "The last clip is on its way…",
            Fetch::Arrived => "The last clip is here now.",
            Fetch::Failed(why) => why,
        });
        let lines = words::device_detail(d, &view.devices, (self.clock)());
        let spoken: Vec<_> = lines.iter().map(|l| l.trim_end_matches('.')).collect();
        let shown = div()
            .flex()
            .flex_col()
            .gap(SPACE_XS)
            .text_size(SMALL_TEXT)
            .line_height(px(14.))
            .text_color(theme.quiet)
            .children(lines.clone());
        div()
            .flex()
            .flex_col()
            .gap(SPACE_S)
            // In line with the name.
            .pl(SPACE_M + px(12.) + SPACE_S)
            .pr(SPACE_M)
            .pt(SPACE_XS)
            .pb(SPACE_M)
            .child(live_text(
                format!("{}-detail", id.to_text()),
                spoken.join(". ") + ".",
                shown,
            ))
            .children(fetched.map(|words| {
                let shown = div().text_size(SMALL_TEXT).child(words);
                live_text(format!("{}-fetch", id.to_text()), words, shown)
            }))
            .child(div().flex().gap(SPACE_S).children(get).child(remove))
    }

    fn render_last(&self, c: &LastClip, view: &View, theme: &Theme) -> Div {
        let what = words::clip_kind(c);
        let line = format!("{what} · {}", words::clip_status(c, view, true));
        let spoken = format!("{what} · {}", words::clip_status(c, view, false));
        // One line is enough to recognise it. While the popup is closed, no
        // screen reader should come across it either.
        let preview = c.preview.clone().filter(|_| self.shown);
        div()
            .flex()
            .flex_col()
            .gap(SPACE_XS)
            .child(render_section("last-title", "Last copied", theme))
            .when_some(preview, |d, p| d.child(text("last-text", p).truncate()))
            .child(live_text(
                "last-status",
                spoken,
                div()
                    .text_size(SMALL_TEXT)
                    .text_color(theme.quiet)
                    .child(line),
            ))
    }

    fn render_below_devices(&self, view: &View, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let paused = view.paused;
        div()
            .flex()
            .items_center()
            .child(
                button(
                    self.controls.add("add", cx),
                    "Pair another device",
                    ButtonKind::Normal,
                    theme,
                )
                .on_press(cx.listener(|me, _, w, cx| me.go(Page::Pair, w, cx))),
            )
            .child(div().flex_1())
            // The switch says this itself.
            .child(div().mr(SPACE_S).text_color(theme.quiet).child("Sync"))
            .child(
                switch(self.controls.add("sync", cx), "Sync", !paused, theme).on_press(
                    cx.listener(move |me, _, _, _| me.send(Command::SetPaused { paused: !paused })),
                ),
            )
    }
}
