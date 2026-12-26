//! How high the popup would like to be, and scrolling to what has the focus.

use super::Popup;
use crate::controls::Zone;
use gpui::{Bounds, Context, FocusHandle, Pixels, ScrollHandle, Window, point, px};

impl Popup {
    /// Runs when everything has its place. Takes the height that all of it would
    /// like to have, and scrolls to what the keyboard has just moved to.
    pub(super) fn after_layout(
        &mut self,
        parts: &[Bounds<Pixels>],
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let around = parts.iter().map(|b| b.size.height);
        let shown = self.middle_scroll.bounds();
        let all = self.middle_scroll.bounds_for_item(0).unwrap_or(shown);
        let height = around.sum::<Pixels>() - shown.size.height + all.size.height;
        let grown = self.height != height.ceil();
        self.height = height.ceil();
        if self.scroll_to_focus(window.focused(cx)) || grown {
            // What is asked for while a picture is being made would be ignored.
            let me = cx.entity();
            cx.defer(move |cx| me.update(cx, |_, cx| cx.notify()));
        }
    }

    /// Says whether it had to move anything.
    fn scroll_to_focus(&mut self, focus: Option<FocusHandle>) -> bool {
        if focus == self.revealed {
            return false;
        }
        self.revealed = focus;
        let mut moved = px(0.);
        if let Some((mut place, zone)) = self.controls.focused_bounds()
            && zone != Zone::Fixed
        {
            // With its ring.
            place = place.dilate(px(4.));
            if zone == Zone::Nearby {
                moved = reveal(&self.nearby_scroll, place);
                place.origin.y += moved;
            }
            moved = moved.abs() + reveal(&self.middle_scroll, place).abs();
        }
        moved != px(0.)
    }
}

/// Scrolls just enough, and says by how much.
fn reveal(list: &ScrollHandle, place: Bounds<Pixels>) -> Pixels {
    let view = list.bounds();
    let by = if place.top() < view.top() || place.size.height > view.size.height {
        view.top() - place.top()
    } else if place.bottom() > view.bottom() {
        view.bottom() - place.bottom()
    } else {
        return px(0.);
    };
    let before = list.offset();
    let y = (before.y + by).clamp(-list.max_offset().y, px(0.));
    list.set_offset(point(before.x, y));
    y - before.y
}
