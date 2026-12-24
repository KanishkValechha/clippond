//! What can be pressed: buttons, rows and switches, and the ring around them.

use super::{Control, Icon};
use crate::theme::*;
use gpui::{
    App, Bounds, BoxShadow, Div, FocusHandle, IntoElement, Pixels, Role, SharedString, Stateful,
    Toggled, Window, canvas, div, prelude::*, px,
};

#[derive(Clone, Copy, PartialEq)]
pub enum ButtonKind {
    /// The one that Return should be for.
    Primary,
    /// The same before it can be pressed.
    NotYet,
    Normal,
    /// Does something that can't be undone here.
    Danger,
}

pub fn ring(theme: &Theme) -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(0.), theme.ring).spread_radius(px(3.))]
}

/// The same as [`ring`] for what can be seen through, where a shadow would fill the
/// whole face. It is drawn only while the keyboard is in use.
fn outline(
    focus: &FocusHandle,
    (outside, radius): (Pixels, Pixels),
    theme: &Theme,
) -> impl IntoElement {
    let (focus, colour) = (focus.clone(), theme.ring);
    let paint = move |b: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        if focus.is_focused(window) && window.last_input_was_keyboard() {
            window.paint_quad(
                gpui::outline(b.dilate(outside), colour, gpui::BorderStyle::Solid)
                    .border_widths(outside.max(px(2.)))
                    .corner_radii(radius + outside),
            );
        }
    };
    canvas(|_, _, _| (), paint).absolute().inset_0()
}

/// Anything that can be pressed. It has no face yet. `ring` is how far outside the
/// ring is, and how round the control.
fn pressable(
    control: Control,
    role: Role,
    label: impl Into<SharedString>,
    ring: (Pixels, Pixels),
    theme: &Theme,
) -> Stateful<Div> {
    div()
        .id(control.id.clone())
        .role(role)
        .aria_label(label)
        .relative()
        .child(control.mark_bounds())
        .child(outline(&control.focus, ring, theme))
        .track_focus(&control.focus.tab_stop(control.tab_stop))
}

pub fn button(
    control: Control,
    label: impl Into<SharedString>,
    kind: ButtonKind,
    theme: &Theme,
) -> Stateful<Div> {
    let label = label.into();
    let (face, hover, pressed, text) = match kind {
        ButtonKind::Primary => {
            let darker = |by| theme.accent.blend(gpui::black().opacity(by));
            (theme.accent, darker(0.08), darker(0.18), theme.on_accent)
        }
        ButtonKind::NotYet => {
            let face = theme.fill();
            (face, face, face, theme.quiet)
        }
        ButtonKind::Danger => {
            let darker = |by| theme.danger().blend(gpui::black().opacity(by));
            (theme.danger(), darker(0.08), darker(0.18), theme.on_accent)
        }
        ButtonKind::Normal => (
            theme.fill(),
            theme.fill_hover(),
            theme.fill_pressed(),
            theme.text,
        ),
    };
    pressable(
        control,
        Role::Button,
        label.clone(),
        (px(3.), RADIUS),
        theme,
    )
    .h(CONTROL_HEIGHT)
    .px(SPACE_M)
    .flex()
    .flex_none()
    .items_center()
    .justify_center()
    .rounded(RADIUS)
    .bg(face)
    .text_color(text)
    .hover(move |s| s.bg(hover))
    .active(move |s| s.bg(pressed))
    .when(theme.contrast, |b| b.border_1().border_color(theme.line))
    .max_w_full()
    .child(div().min_w_0().truncate().child(label))
}

/// A square button with a symbol. The label is for those who can't see it.
pub fn icon_button(
    control: Control,
    label: impl Into<SharedString>,
    icon: Icon,
    theme: &Theme,
) -> Stateful<Div> {
    let (hover, pressed) = (theme.fill_hover(), theme.fill_pressed());
    pressable(control, Role::Button, label, (px(3.), RADIUS), theme)
        .size(CONTROL_HEIGHT)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(RADIUS)
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
        .child(icon.draw(theme.quiet))
}

/// A whole row that can be pressed. It has no background of its own, and its ring
/// is inside, where no list cuts it off.
pub fn row_button(
    control: Control,
    label: impl Into<SharedString>,
    radius: Pixels,
    theme: &Theme,
) -> Stateful<Div> {
    let (hover, pressed) = (theme.fill_hover(), theme.fill_pressed());
    pressable(control, Role::Button, label, (px(0.), radius), theme)
        .w_full()
        .flex()
        .flex_none()
        .gap(SPACE_S)
        .px(SPACE_M)
        .py(SPACE_S)
        .rounded(radius)
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
}

pub fn switch(
    control: Control,
    label: impl Into<SharedString>,
    on: bool,
    theme: &Theme,
) -> Stateful<Div> {
    pressable(control, Role::Switch, label, (px(3.), px(10.)), theme)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .flex()
        .flex_none()
        .items_center()
        .w(px(36.))
        .h(px(20.))
        .p(px(2.))
        .rounded_full()
        .bg(if on {
            theme.accent
        } else {
            theme.fill_pressed()
        })
        .when(theme.contrast, |b| b.border_1().border_color(theme.line))
        .when(on, |d| d.justify_end())
        .child(
            div()
                .size(px(16.))
                .rounded_full()
                .bg(gpui::white())
                .shadow(vec![
                    BoxShadow::new(px(0.), px(1.), gpui::black().opacity(0.2)).blur_radius(px(1.)),
                ]),
        )
}
