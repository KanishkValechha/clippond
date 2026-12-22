//! The few controls the app needs. Each one has a stable ID, a role and a label,
//! takes the keyboard focus, and shows a ring when it got it by keyboard.
//!
//! [`Controls`] knows which ones there are. GPUI drops the focus when its control
//! disappears, and doesn't scroll to one that is out of sight.

use crate::theme::*;
use clipsync_core::api::DeviceState;
use gpui::{
    AccessibleAction, AnyElement, App, Bounds, BoxShadow, ClickEvent, Div, Element, ElementId,
    FocusHandle, FontWeight, GlobalElementId, InspectorElementId, IntoElement, LayoutId,
    PathBuilder, Pixels, Role, SharedString, Stateful, Toggled, Window, accesskit, canvas, div,
    fill, point, prelude::*, px, size,
};
use std::{
    cell::{Cell, RefCell},
    f32::consts::{PI, TAU},
    rc::Rc,
};

/// Which part of the popup a control is in, and so what may have to scroll to
/// bring it into sight.
#[derive(Clone, Copy, PartialEq, Default)]
pub enum Zone {
    #[default]
    Fixed,
    Middle,
    /// The list of computers in the middle.
    Nearby,
}

type Placed = Rc<Cell<Option<(Bounds<Pixels>, Zone)>>>;

/// The controls of the picture being made and of the one before, in order.
#[derive(Default)]
pub struct Controls {
    now: RefCell<Vec<(ElementId, FocusHandle)>>,
    before: RefCell<Vec<(ElementId, FocusHandle)>>,
    zone: Cell<Zone>,
    /// Where the one with the focus ended up.
    placed: Placed,
}

/// The place of one control.
pub struct Spot {
    id: ElementId,
    pub focus: FocusHandle,
    zone: Zone,
    placed: Placed,
    tab_stop: bool,
}

impl Controls {
    /// Call before each picture.
    pub fn begin(&self) {
        self.before.replace(self.now.take());
        self.placed.set(None);
        self.enter(Zone::Fixed);
    }

    pub fn enter(&self, zone: Zone) {
        self.zone.set(zone);
    }

    pub fn spot(&self, id: impl Into<ElementId>, cx: &App) -> Spot {
        let id = id.into();
        let before = self.before.borrow();
        let known = before.iter().find(|(i, _)| *i == id);
        let focus = known.map_or_else(|| cx.focus_handle(), |(_, f)| f.clone());
        self.add(id, focus)
    }

    /// For a control that keeps its own focus handle.
    pub fn add(&self, id: impl Into<ElementId>, focus: FocusHandle) -> Spot {
        let id = id.into();
        self.now.borrow_mut().push((id.clone(), focus.clone()));
        let (zone, placed) = (self.zone.get(), self.placed.clone());
        Spot {
            id,
            focus,
            zone,
            placed,
            tab_stop: true,
        }
    }

    pub fn find(&self, id: &ElementId) -> Option<FocusHandle> {
        let now = self.now.borrow();
        now.iter().find(|(i, _)| i == id).map(|(_, f)| f.clone())
    }

    /// Where the focus may go by itself once its control is gone. Whoever pressed
    /// Return there may press it again, so only from one "Dismiss" to the next.
    pub fn instead_of(&self, gone: &FocusHandle) -> Option<FocusHandle> {
        let dismiss = |id: &ElementId| matches!(id, ElementId::NamedInteger(n, _) if n == DISMISS);
        let before = self.before.borrow();
        let i = before.iter().position(|(_, f)| f == gone)?;
        let (all, now) = (before.iter().enumerate(), self.now.borrow());
        let mut near: Vec<_> = all.filter(|(_, (id, _))| dismiss(id)).collect();
        // Those after it first.
        near.sort_by_key(|(at, _)| (*at < i, at.abs_diff(i)));
        let still = |id: &ElementId| now.iter().find(|(n, _)| n == id).map(|(_, f)| f.clone());
        let is_one = dismiss(&before[i].0);
        near.into_iter()
            .filter(|_| is_one)
            .find_map(|(_, (id, _))| still(id))
    }

    /// Where the control with the focus is, if one has it.
    pub fn placed(&self) -> Option<(Bounds<Pixels>, Zone)> {
        self.placed.get()
    }
}

impl Spot {
    /// Tab stops at one row of a list, and arrows go on from there.
    pub fn tab_stop(mut self, yes: bool) -> Self {
        self.tab_stop = yes;
        self
    }

    /// Notes where the control is. Goes inside of it, or beside it in a parent of
    /// the same size.
    pub fn mark(&self) -> impl IntoElement + use<> {
        let (focus, zone, placed) = (self.focus.clone(), self.zone, self.placed.clone());
        let note = move |b, window: &mut Window, _: &mut App| {
            if focus.is_focused(window) {
                placed.set(Some((b, zone)));
            }
        };
        canvas(note, |_, (), _, _| ()).absolute().inset_0()
    }
}

pub trait Press {
    /// For the mouse, the keyboard and screen readers. On its own GPUI turns a press
    /// by a screen reader into a click at the middle of the control. For one that is
    /// scrolled out of sight, that would hit something else.
    fn on_press(self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self;
}

impl Press for Stateful<Div> {
    fn on_press(self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        let f = Rc::new(f);
        let same = f.clone();
        self.on_click(move |e, window, cx| f(e, window, cx))
            .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                same(&ClickEvent::default(), window, cx);
            })
    }
}

/// The name in the IDs of the buttons that take away a notice.
pub const DISMISS: &str = "dismiss";

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// The one that Return should be for.
    Main,
    /// The same before it can be pressed.
    NotYet,
    Normal,
    /// Does something that can't be undone here.
    Danger,
}

pub fn ring(t: &Theme) -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(0.), t.ring).spread_radius(px(3.))]
}

/// The same as [`ring`] for what can be seen through, where a shadow would fill the
/// whole face. It is drawn only while the keyboard is in use.
fn outline(
    focus: &FocusHandle,
    (outside, radius): (Pixels, Pixels),
    t: &Theme,
) -> impl IntoElement {
    let (focus, colour) = (focus.clone(), t.ring);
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
    spot: Spot,
    role: Role,
    label: impl Into<SharedString>,
    ring: (Pixels, Pixels),
    t: &Theme,
) -> Stateful<Div> {
    div()
        .id(spot.id.clone())
        .role(role)
        .aria_label(label)
        .relative()
        .child(spot.mark())
        .child(outline(&spot.focus, ring, t))
        .track_focus(&spot.focus.tab_stop(spot.tab_stop))
}

pub fn button(spot: Spot, label: impl Into<SharedString>, kind: Kind, t: &Theme) -> Stateful<Div> {
    let label = label.into();
    let (face, hover, pressed, text) = match kind {
        Kind::Main => {
            let darker = |by| t.accent.blend(gpui::black().opacity(by));
            (t.accent, darker(0.08), darker(0.18), t.on_accent)
        }
        Kind::NotYet => {
            let face = t.fill();
            (face, face, face, t.quiet)
        }
        Kind::Danger => {
            let darker = |by| t.danger().blend(gpui::black().opacity(by));
            (t.danger(), darker(0.08), darker(0.18), t.on_accent)
        }
        Kind::Normal => (t.fill(), t.fill_hover(), t.fill_pressed(), t.text),
    };
    pressable(spot, Role::Button, label.clone(), (px(3.), RADIUS), t)
        .h(CONTROL)
        .px(S3)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(RADIUS)
        .bg(face)
        .text_color(text)
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
        .when(t.contrast, |b| b.border_1().border_color(t.line))
        .max_w_full()
        .child(div().min_w_0().truncate().child(label))
}

/// A square button with a symbol. The label is for those who can't see it.
pub fn icon_button(
    spot: Spot,
    label: impl Into<SharedString>,
    icon: Icon,
    t: &Theme,
) -> Stateful<Div> {
    let (hover, pressed) = (t.fill_hover(), t.fill_pressed());
    pressable(spot, Role::Button, label, (px(3.), RADIUS), t)
        .size(CONTROL)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(RADIUS)
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
        .child(icon.draw(t.quiet))
}

/// A whole row that can be pressed. It has no background of its own, and its ring
/// is inside, where no list cuts it off.
pub fn row_button(
    spot: Spot,
    label: impl Into<SharedString>,
    radius: Pixels,
    t: &Theme,
) -> Stateful<Div> {
    let (hover, pressed) = (t.fill_hover(), t.fill_pressed());
    pressable(spot, Role::Button, label, (px(0.), radius), t)
        .w_full()
        .flex()
        .flex_none()
        .gap(S2)
        .px(S3)
        .py(S2)
        .rounded(radius)
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
}

pub fn switch(spot: Spot, label: impl Into<SharedString>, on: bool, t: &Theme) -> Stateful<Div> {
    pressable(spot, Role::Switch, label, (px(3.), px(10.)), t)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .flex()
        .flex_none()
        .items_center()
        .w(px(36.))
        .h(px(20.))
        .p(px(2.))
        .rounded_full()
        .bg(if on { t.accent } else { t.fill_pressed() })
        .when(t.contrast, |b| b.border_1().border_color(t.line))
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

/// Text that a screen reader stops at, and reads as this instead if given.
pub fn text(id: impl Into<ElementId>, shown: impl Into<SharedString>) -> Stateful<Div> {
    let shown = shown.into();
    said(id, shown.clone(), shown)
}

pub fn said(
    id: impl Into<ElementId>,
    shown: impl Into<SharedString>,
    spoken: impl Into<SharedString>,
) -> Stateful<Div> {
    // macOS reads the value of a text, and other systems its label.
    let spoken = spoken.into();
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(spoken.clone())
        .aria_value(spoken)
        .child(shown.into())
}

/// Text that is read out whenever it changes, wherever the reader is. GPUI's own
/// elements can't be marked as live, so this one writes the mark itself.
pub struct Live {
    id: ElementId,
    text: SharedString,
    content: Option<AnyElement>,
}

pub fn live(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    content: impl IntoElement,
) -> Live {
    Live {
        id: id.into(),
        text: text.into(),
        content: Some(content.into_any_element()),
    }
}

// GPUI's picture of the tree leaves this mark out, so tests look here.
#[cfg(test)]
thread_local! {
    pub static MARKED: RefCell<Vec<(ElementId, Option<accesskit::Live>)>> =
        const { RefCell::new(Vec::new()) };
}

impl Element for Live {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let mut content = self
            .content
            .take()
            .unwrap_or_else(|| div().into_any_element());
        (content.request_layout(window, cx), content)
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        content: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        content.prepaint(window, cx);
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        content: &mut AnyElement,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        content.paint(window, cx);
    }
    fn a11y_role(&self) -> Option<Role> {
        Some(Role::Label)
    }
    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        node.set_live(accesskit::Live::Polite);
        node.set_label(self.text.to_string());
        node.set_value(self.text.to_string());
        #[cfg(test)]
        MARKED.with_borrow_mut(|m| m.push((self.id.clone(), node.live())));
    }
}

/// Small line drawings in a 16 point square.
#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Back,
    Forward,
    Down,
    Close,
    Settings,
    Warning,
    /// A ring, and a ring with a tick in it.
    Waiting,
    Done,
}

impl Icon {
    pub fn draw(self, colour: gpui::Hsla) -> impl IntoElement {
        let paint = move |b: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
            let at = |x: f32, y: f32| b.origin + point(px(x), px(y));
            let line = |points: &[(f32, f32)], window: &mut Window| {
                let mut p = PathBuilder::stroke(px(1.5));
                p.move_to(at(points[0].0, points[0].1));
                for &(x, y) in &points[1..] {
                    p.line_to(at(x, y));
                }
                if let Ok(path) = p.build() {
                    window.paint_path(path, colour);
                }
            };
            let dot = |x: f32, y: f32, r: f32, window: &mut Window| {
                let square = Bounds::new(at(x - r, y - r), size(px(r * 2.), px(r * 2.)));
                window.paint_quad(fill(square, colour).corner_radii(px(r)));
            };
            match self {
                Icon::Back => line(&[(10., 3.5), (5.5, 8.), (10., 12.5)], window),
                Icon::Forward => line(&[(6., 3.5), (10.5, 8.), (6., 12.5)], window),
                Icon::Down => line(&[(3.5, 6.), (8., 10.5), (12.5, 6.)], window),
                Icon::Close => {
                    line(&[(4.5, 4.5), (11.5, 11.5)], window);
                    line(&[(11.5, 4.5), (4.5, 11.5)], window);
                }
                Icon::Waiting | Icon::Done => {
                    let ring = Bounds::new(at(1.5, 1.5), size(px(13.), px(13.)));
                    window.paint_quad(
                        gpui::outline(ring, colour, gpui::BorderStyle::Solid)
                            .border_widths(px(1.5))
                            .corner_radii(px(6.5)),
                    );
                    if self == Icon::Done {
                        line(&[(5., 8.2), (7.2, 10.3), (11., 5.8)], window);
                    }
                }
                // Two sliders, because small gears turn to mush.
                Icon::Settings => {
                    line(&[(1.5, 5.), (8., 5.)], window);
                    line(&[(13., 5.), (14.5, 5.)], window);
                    line(&[(1.5, 11.), (3., 11.)], window);
                    line(&[(8., 11.), (14.5, 11.)], window);
                    dot(10.5, 5., 2.5, window);
                    dot(5.5, 11., 2.5, window);
                }
                Icon::Warning => {
                    line(
                        &[(8., 2.5), (14.5, 13.5), (1.5, 13.5), (8., 2.5), (8.4, 3.2)],
                        window,
                    );
                    line(&[(8., 6.5), (8., 10.)], window);
                    dot(8., 11.8, 0.9, window);
                }
            }
        };
        canvas(|_, _, _| (), paint).size(px(16.)).flex_none()
    }
}

/// The state of a device as a shape that differs without its colour too: a full
/// disc, a half one, an open arc, a crescent and an empty ring.
pub fn state_mark(state: DeviceState, t: &Theme) -> impl IntoElement + use<> {
    let colour = match state {
        DeviceState::Connected => t.good,
        DeviceState::Checking | DeviceState::Reconnecting => t.waiting,
        DeviceState::Asleep | DeviceState::NotReachable => t.quiet,
    };
    let paint = move |b: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let centre = b.center();
        let r = 4.25_f32;
        let on = |a: f32, r: f32| centre + point(px(r * a.cos()), px(r * a.sin()));
        // From one angle to another, in small steps.
        let arc = |p: &mut PathBuilder, r: f32, from: f32, to: f32| {
            for i in 0..=24 {
                p.line_to(on(from + (to - from) * i as f32 / 24., r));
            }
        };
        let ring = |from: f32, to: f32, window: &mut Window| {
            let mut p = PathBuilder::stroke(px(1.5));
            p.move_to(on(from, r));
            arc(&mut p, r, from, to);
            if let Ok(path) = p.build() {
                window.paint_path(path, colour);
            }
        };
        let solid = |mut p: PathBuilder, window: &mut Window| {
            p.close();
            if let Ok(path) = p.build() {
                window.paint_path(path, colour);
            }
        };
        match state {
            DeviceState::Connected => {
                let r = px(5.);
                let disc = Bounds::new(centre - point(r, r), size(r * 2., r * 2.));
                window.paint_quad(fill(disc, colour).corner_radii(r));
            }
            DeviceState::Checking => {
                ring(0., TAU, window);
                let mut p = PathBuilder::fill();
                p.move_to(on(PI / 2., r));
                arc(&mut p, r, PI / 2., PI * 1.5);
                solid(p, window);
            }
            DeviceState::Reconnecting => ring(-PI / 2., PI, window),
            DeviceState::Asleep => {
                // A disc without what a second one, to the upper right, covers.
                let (r, cut, away, towards) = (5.25_f32, 4.5_f32, 3.2_f32, -PI / 4.);
                let there = on(towards, away);
                let half = ((away * away + r * r - cut * cut) / (2. * away * r)).acos();
                let half_cut = ((away * away + cut * cut - r * r) / (2. * away * cut)).acos();
                let mut p = PathBuilder::fill();
                p.move_to(on(towards + half, r));
                arc(&mut p, r, towards + half, towards + TAU - half);
                for i in 0..=24 {
                    let a = towards + PI + half_cut * (1. - i as f32 / 12.);
                    p.line_to(there + point(px(cut * a.cos()), px(cut * a.sin())));
                }
                solid(p, window);
            }
            DeviceState::NotReachable => ring(0., TAU, window),
        }
    };
    canvas(|_, _, _| (), paint).size(px(12.)).flex_none()
}

/// What is seen goes inside of it.
pub fn heading(id: &'static str, words: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        // `Role::Heading` reaches macOS as "Heading", which it doesn't know. This
        // one arrives as "AXHeading". Seen in accesskit_macos 0.26.3.
        .role(Role::DocSubtitle)
        .aria_level(1)
        .aria_label(words)
        .text_size(TITLE)
        .font_weight(FontWeight::SEMIBOLD)
}
