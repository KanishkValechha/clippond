//! Text that a screen reader stops at, reads out when it changes, or finds its way by.

use crate::theme::*;
use gpui::{
    AnyElement, App, Bounds, Div, Element, ElementId, FontWeight, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Role, SharedString, Stateful, Window,
    accesskit, div, prelude::*,
};
#[cfg(test)]
use std::cell::RefCell;

/// Text that a screen reader stops at.
pub fn text(id: impl Into<ElementId>, shown: impl Into<SharedString>) -> Stateful<Div> {
    let shown = shown.into();
    text_spoken_as(id, shown.clone(), shown)
}

/// The same, but read out in other words than it shows.
pub fn text_spoken_as(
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
pub struct LiveText {
    id: ElementId,
    text: SharedString,
    content: Option<AnyElement>,
}

pub fn live_text(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    content: impl IntoElement,
) -> LiveText {
    LiveText {
        id: id.into(),
        text: text.into(),
        content: Some(content.into_any_element()),
    }
}

// GPUI's picture of the tree leaves this mark out, so tests look here.
#[cfg(test)]
thread_local! {
    pub static LIVE_MARKS: RefCell<Vec<(ElementId, Option<accesskit::Live>)>> =
        const { RefCell::new(Vec::new()) };
}

impl Element for LiveText {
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
        LIVE_MARKS.with_borrow_mut(|m| m.push((self.id.clone(), node.live())));
    }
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
        .text_size(TITLE_TEXT)
        .font_weight(FontWeight::SEMIBOLD)
}
