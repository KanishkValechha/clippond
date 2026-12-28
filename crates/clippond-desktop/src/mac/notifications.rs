//! Hearing of what macOS announces.

use block2::RcBlock;
use objc2_app_kit::{
    NSApplicationDidChangeScreenParametersNotification, NSWindowDidMoveNotification,
    NSWindowDidResizeNotification,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSNotificationName, NSOperationQueue,
};
use std::ptr::NonNull;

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

/// Calls back on the main thread when any window of the app, the one around the icon
/// as well, has another place or size.
pub fn on_window_moves(moved: impl Fn() + Clone + 'static) {
    let center = NSNotificationCenter::defaultCenter();
    // SAFETY: as above.
    for name in unsafe { [NSWindowDidMoveNotification, NSWindowDidResizeNotification] } {
        observe(&center, name, None, moved.clone());
    }
}

/// Without a queue it runs where the notification is posted, and before posting it
/// returns. So that has to be the main thread.
pub(super) fn observe(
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
