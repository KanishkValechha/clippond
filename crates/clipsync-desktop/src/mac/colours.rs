//! The theme as macOS has it right now.

use crate::theme::Theme;
use block2::RcBlock;
use gpui::{Hsla, Rgba};
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSApplicationDidChangeScreenParametersNotification, NSColor, NSColorSpace,
    NSSystemColorsDidChangeNotification, NSWorkspace,
    NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSNotificationName, NSOperationQueue,
};
use std::{cell::Cell, ptr::NonNull, rc::Rc};

fn convert(c: &NSColor) -> Option<Hsla> {
    let c = c.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
    Some(
        Rgba {
            r: c.redComponent() as f32,
            g: c.greenComponent() as f32,
            b: c.blueComponent() as f32,
            a: c.alphaComponent() as f32,
        }
        .into(),
    )
}

/// `dark` only matters for a colour that can't be converted, which none of
/// these are known to be.
pub fn theme(mtm: MainThreadMarker, dark: bool) -> Theme {
    let found = Rc::new(Cell::new(Theme::standard(dark)));
    let out = found.clone();
    let contrast = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldIncreaseContrast();
    let look = RcBlock::new(move || {
        let s = Theme::standard(dark);
        let or = |c: &NSColor, fallback| convert(c).unwrap_or(fallback);
        out.set(
            Theme {
                window: or(&NSColor::windowBackgroundColor(), s.window),
                text: or(&NSColor::labelColor(), s.text),
                quiet: or(&NSColor::secondaryLabelColor(), s.quiet),
                line: or(&NSColor::separatorColor(), s.line),
                field: or(&NSColor::controlBackgroundColor(), s.field),
                accent: or(&NSColor::controlAccentColor(), s.accent),
                on_accent: or(&NSColor::alternateSelectedControlTextColor(), s.on_accent),
                ring: or(&NSColor::keyboardFocusIndicatorColor(), s.ring),
                good: or(&NSColor::systemGreenColor(), s.good),
                waiting: or(&NSColor::systemOrangeColor(), s.waiting),
                bad: or(&NSColor::systemRedColor(), s.bad),
                contrast,
            }
            .readable(),
        );
    });
    // These colours mean something else in light and in dark.
    let app = NSApplication::sharedApplication(mtm);
    app.effectiveAppearance()
        .performAsCurrentDrawingAppearance(&look);
    found.get()
}

pub fn reduce_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// Calls back on the main thread when the accent colour or the contrast changes.
/// Light and dark come from GPUI.
pub fn on_change(changed: impl Fn() + Clone + 'static) {
    let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: AppKit's constants are always there.
    let (colours, options) = unsafe {
        (
            NSSystemColorsDidChangeNotification,
            NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
        )
    };
    observe(
        &NSNotificationCenter::defaultCenter(),
        colours,
        None,
        changed.clone(),
    );
    observe(&workspace, options, None, changed);
}

/// Calls back on the main thread when a display comes, goes or changes.
pub fn on_displays_change(changed: impl Fn() + 'static) {
    let center = NSNotificationCenter::defaultCenter();
    // SAFETY: as above.
    observe(
        &center,
        unsafe { NSApplicationDidChangeScreenParametersNotification },
        None,
        changed,
    );
}

/// Without a queue it runs where the notification is posted, and before posting it
/// returns. So that has to be the main thread.
pub fn observe(
    center: &NSNotificationCenter,
    name: &NSNotificationName,
    queue: Option<&NSOperationQueue>,
    f: impl Fn() + 'static,
) {
    let block = RcBlock::new(move |_: NonNull<NSNotification>| f());
    // SAFETY: it runs on the main thread, either way. It is wanted for as long as
    // the app runs.
    std::mem::forget(unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(name), None, queue, &block)
    });
}
