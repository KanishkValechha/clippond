//! The few controls the app needs. Each one has a stable ID, a role and a label,
//! takes the keyboard focus, and shows a ring when it got it by keyboard.
//!
//! [`Controls`] knows which ones there are. GPUI drops the focus when its control
//! disappears, and doesn't scroll to one that is out of sight.

mod buttons;
mod icons;
mod text;

pub use buttons::{ButtonKind, button, icon_button, ring, row_button, switch};
pub use icons::{Icon, state_icon};
#[cfg(test)]
pub use text::LIVE_MARKS;
pub use text::{heading, live_text, text, text_spoken_as};

use gpui::{
    AccessibleAction, App, Bounds, ClickEvent, Div, ElementId, FocusHandle, Pixels, Stateful,
    Window, canvas, prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// The name in the IDs of the buttons that take away a notice.
pub const DISMISS: &str = "dismiss";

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

/// Where the control with the focus is, if one has it.
type FocusedBounds = Rc<Cell<Option<(Bounds<Pixels>, Zone)>>>;

/// The controls of the frame being made and of the one before, in order.
#[derive(Default)]
pub struct Controls {
    now: RefCell<Vec<(ElementId, FocusHandle)>>,
    before: RefCell<Vec<(ElementId, FocusHandle)>>,
    /// The zone of the controls that are added next.
    zone: Cell<Zone>,
    focused_bounds: FocusedBounds,
}

/// One control, before it is given a face.
pub struct Control {
    id: ElementId,
    focus: FocusHandle,
    zone: Zone,
    focused_bounds: FocusedBounds,
    tab_stop: bool,
}

impl Controls {
    /// Call before each frame.
    pub fn begin_frame(&self) {
        self.before.replace(self.now.take());
        self.focused_bounds.set(None);
        self.set_zone(Zone::Fixed);
    }

    pub fn set_zone(&self, zone: Zone) {
        self.zone.set(zone);
    }

    pub fn add(&self, id: impl Into<ElementId>, cx: &App) -> Control {
        let id = id.into();
        let before = self.before.borrow();
        let known = before.iter().find(|(i, _)| *i == id);
        let focus = known.map_or_else(|| cx.focus_handle(), |(_, f)| f.clone());
        self.add_with_focus(id, focus)
    }

    /// For a control that keeps its own focus handle.
    pub fn add_with_focus(&self, id: impl Into<ElementId>, focus: FocusHandle) -> Control {
        let id = id.into();
        self.now.borrow_mut().push((id.clone(), focus.clone()));
        Control {
            id,
            focus,
            zone: self.zone.get(),
            focused_bounds: self.focused_bounds.clone(),
            tab_stop: true,
        }
    }

    pub fn find(&self, id: &ElementId) -> Option<FocusHandle> {
        let now = self.now.borrow();
        now.iter().find(|(i, _)| i == id).map(|(_, f)| f.clone())
    }

    /// The "Dismiss" nearest to one that is gone, for the focus to go to. From any
    /// other control it goes nowhere by itself, because whoever pressed Return there
    /// may press it again.
    pub fn next_dismiss(&self, gone: &FocusHandle) -> Option<FocusHandle> {
        let is_dismiss =
            |id: &ElementId| matches!(id, ElementId::NamedInteger(n, _) if n == DISMISS);
        let before = self.before.borrow();
        let was_at = before.iter().position(|(_, f)| f == gone)?;
        if !is_dismiss(&before[was_at].0) {
            return None;
        }
        let all = before.iter().enumerate();
        let mut near: Vec<_> = all.filter(|(_, (id, _))| is_dismiss(id)).collect();
        // Those after it first.
        near.sort_by_key(|(at, _)| (*at < was_at, at.abs_diff(was_at)));
        near.into_iter().find_map(|(_, (id, _))| self.find(id))
    }

    /// Where the control with the focus is, if one has it.
    pub fn focused_bounds(&self) -> Option<(Bounds<Pixels>, Zone)> {
        self.focused_bounds.get()
    }
}

impl Control {
    /// Tab stops at one row of a list, and arrows go on from there.
    pub fn tab_stop(mut self, yes: bool) -> Self {
        self.tab_stop = yes;
        self
    }

    /// Notes where the control is. Goes inside of it, or beside it in a parent of
    /// the same size.
    pub fn mark_bounds(&self) -> impl IntoElement + use<> {
        let (focus, zone) = (self.focus.clone(), self.zone);
        let focused_bounds = self.focused_bounds.clone();
        let note = move |bounds, window: &mut Window, _: &mut App| {
            if focus.is_focused(window) {
                focused_bounds.set(Some((bounds, zone)));
            }
        };
        canvas(note, |_, (), _, _| ()).absolute().inset_0()
    }
}

pub trait OnPress {
    /// For the mouse, the keyboard and screen readers. On its own GPUI turns a press
    /// by a screen reader into a click at the middle of the control. For one that is
    /// scrolled out of sight, that would hit something else.
    fn on_press(self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self;
}

impl OnPress for Stateful<Div> {
    fn on_press(self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        let f = Rc::new(f);
        let same = f.clone();
        self.on_click(move |e, window, cx| f(e, window, cx))
            .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                same(&ClickEvent::default(), window, cx);
            })
    }
}
