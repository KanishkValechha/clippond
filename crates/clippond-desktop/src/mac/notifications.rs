//! Hearing of what macOS announces.

use block2::RcBlock;
use objc2_app_kit::NSApplicationDidChangeScreenParametersNotification;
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
