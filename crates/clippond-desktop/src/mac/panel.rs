//! The window around the popup. GPUI makes it, hidden, and from then on it is
//! placed, shown and hidden here, because GPUI can only place a window relative
//! to a display and says that every display begins at 0,0.
//!
//! AppKit calls back into GPUI from most of these, so none may be called while
//! GPUI is updating something.

use crate::theme;
use gpui::Window;
use objc2::rc::Retained;
use objc2_app_kit::{NSView, NSWindow, NSWindowAnimationBehavior};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Between the menu bar and the popup, and between the popup and the edge.
const GAP: f64 = 4.;
const EDGE: f64 = 8.;

#[derive(Clone)]
pub struct Panel {
    pub window: Retained<NSWindow>,
    pub view: Retained<NSView>,
}

/// Where the popup hangs. In AppKit's coordinates, where up is more.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    /// The middle of the icon.
    pub x: f64,
    /// The lower edge of the menu bar.
    pub y: f64,
    /// The left and right edges of the screen.
    pub left: f64,
    pub right: f64,
    /// The lowest place for a window, above the Dock.
    pub bottom: f64,
}

impl Anchor {
    /// How high the popup can be.
    pub fn room(&self) -> f64 {
        (self.y - GAP - self.bottom - EDGE).floor()
    }

    pub fn frame(&self, height: f64) -> NSRect {
        let width = f64::from(f32::from(theme::POPUP_WIDTH));
        let most = (self.right - EDGE - width).max(self.left + EDGE);
        let x = (self.x - width / 2.).clamp(self.left + EDGE, most).round();
        NSRect::new(
            NSPoint::new(x, self.y - GAP - height),
            NSSize::new(width, height),
        )
    }
}

impl Panel {
    pub fn of(window: &Window) -> Option<Self> {
        let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
        else {
            return None;
        };
        // SAFETY: GPUI hands out the view of a window that exists, on the main
        // thread, and we keep it alive from here on.
        let view = unsafe { Retained::retain(handle.ns_view.as_ptr().cast::<NSView>()) }?;
        let window = view.window()?;
        // GPUI asks for the animation of a utility window. Ours is a fade.
        window.setAnimationBehavior(NSWindowAnimationBehavior::None);
        Some(Self { window, view })
    }

    pub fn show(&self, frame: NSRect, alpha: f64, focus: bool) {
        self.window.setAlphaValue(alpha);
        self.window.setFrame_display(frame, false);
        // The layer still holds the last picture from before. This has AppKit
        // draw a new one in the same transaction that brings up the window.
        self.view.setNeedsDisplay(true);
        if focus {
            self.window.makeKeyAndOrderFront(None);
        } else {
            self.window.orderFrontRegardless();
        }
    }

    /// Whether it is right below a menu bar of this height.
    pub fn hangs_from(&self, bar: f64) -> bool {
        let top = |r: NSRect| r.origin.y + r.size.height;
        let screen = self.window.screen();
        screen.is_some_and(|s| {
            let below = top(s.frame()) - top(self.window.frame());
            (below - bar).abs() <= GAP
        })
    }

    /// How often the display it is on shows a new picture, at the most. Nothing about
    /// the speed of the popup means much without it.
    pub fn refresh_rate(&self) -> f64 {
        let screen = self.window.screen();
        let seconds = screen.map_or(0., |s| s.minimumRefreshInterval());
        if seconds > 0. { 1. / seconds } else { 60. }
    }

    pub fn hide(&self) {
        self.window.orderOut(None);
    }

    pub fn set_alpha(&self, alpha: f64) {
        self.window.setAlphaValue(alpha);
    }

    /// Follows its content, with the upper edge staying where it is.
    pub fn set_height(&self, height: f64) {
        let mut f = self.window.frame();
        f.origin.y += f.size.height - height;
        f.size.height = height;
        self.window.setFrame_display(f, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hangs_centred_and_stays_on_its_screen() {
        // A second screen to the left of the main one and higher up.
        let a = Anchor {
            x: -700.,
            y: 1700.,
            left: -2560.,
            right: 0.,
            bottom: 340.,
        };
        let f = a.frame(500.);
        assert_eq!((f.origin.x, f.origin.y), (-860., 1196.));
        assert_eq!(a.room(), 1348.);
        assert!(a.frame(a.room()).origin.y > a.bottom);
        // Too close to either edge.
        assert_eq!(Anchor { x: -20., ..a }.frame(500.).origin.x, -328.);
        assert_eq!(Anchor { x: -2550., ..a }.frame(500.).origin.x, -2552.);
    }
}
