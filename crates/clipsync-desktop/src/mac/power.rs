//! Sleep, wake and the battery.
//!
//! The network, the lock screen and switching users need nothing here. The engine
//! watches the first, and the clipboard helper the other two.

use super::notifications::observe;
use objc2_app_kit::{
    NSWorkspace, NSWorkspaceDidWakeNotification, NSWorkspaceWillSleepNotification,
};
use objc2_core_foundation::{CFRunLoop, kCFRunLoopCommonModes};
use objc2_foundation::{
    NSNotificationCenter, NSOperationQueue, NSProcessInfo,
    NSProcessInfoPowerStateDidChangeNotification,
};
use objc2_io_kit::{
    IOPSCopyPowerSourcesInfo, IOPSGetProvidingPowerSourceType, IOPSNotificationCreateRunLoopSource,
};
use std::{cell::Cell, ffi::c_void, rc::Rc};

/// Both run on the main thread from inside AppKit. The Mac stays awake for as long
/// as `will_sleep` takes, up to 30 seconds.
pub fn on_sleep(will_sleep: impl Fn() + 'static, did_wake: impl Fn() + 'static) {
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: AppKit's constants are always there.
    let (sleep, wake) = unsafe {
        (
            NSWorkspaceWillSleepNotification,
            NSWorkspaceDidWakeNotification,
        )
    };
    observe(&center, sleep, None, will_sleep);
    observe(&center, wake, None, did_wake);
}

/// Tells our own observers, and nobody else, what the Mac would tell them.
pub fn pretend(sleeps: bool) {
    // SAFETY: as above. This center reaches only this process.
    let name = unsafe {
        if sleeps {
            NSWorkspaceWillSleepNotification
        } else {
            NSWorkspaceDidWakeNotification
        }
    };
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: these two carry nothing.
    unsafe { center.postNotificationName_object(name, None) };
}

/// On the main thread, now and whenever it changes: whether to go easy on power.
pub fn on_battery(tell: impl Fn(bool) + 'static) {
    let last = Cell::new(None);
    let look = Rc::new(move || {
        let now = is_limited(source().as_deref(), low_power_mode());
        if last.replace(Some(now)) != Some(now) {
            tell(now);
        }
    });
    look();
    let same = look.clone();
    // SAFETY: Foundation's constant.
    let name = unsafe { NSProcessInfoPowerStateDidChangeNotification };
    // This one comes on some other thread, so it is asked for on the main one.
    let main = NSOperationQueue::mainQueue();
    observe(
        &NSNotificationCenter::defaultCenter(),
        name,
        Some(&main),
        move || same(),
    );
    let look: Box<dyn Fn()> = Box::new(move || look());
    let context = Box::into_raw(Box::new(look)).cast::<c_void>();
    // SAFETY: the callback gets the box back, which is never freed.
    let changes = unsafe { IOPSNotificationCreateRunLoopSource(Some(changed), context) };
    if let (Some(changes), Some(main)) = (changes, CFRunLoop::main()) {
        // SAFETY: a constant.
        main.add_source(Some(&changes), unsafe { kCFRunLoopCommonModes });
    }
}

unsafe extern "C-unwind" fn changed(context: *mut c_void) {
    // SAFETY: it is what `on_battery` passed in.
    unsafe { (*context.cast::<Box<dyn Fn()>>())() }
}

fn low_power_mode() -> bool {
    NSProcessInfo::processInfo().isLowPowerModeEnabled()
}

fn source() -> Option<String> {
    let all = IOPSCopyPowerSourcesInfo()?;
    // SAFETY: it is what the call above returned.
    let source = unsafe { IOPSGetProvidingPowerSourceType(Some(&all)) }?;
    Some(source.to_string())
}

/// A UPS is a battery as well.
fn is_limited(source: Option<&str>, low_power_mode: bool) -> bool {
    low_power_mode || source.is_some_and(|s| s != "AC Power")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_power_mode_counts_as_a_battery() {
        assert!(!is_limited(Some("AC Power"), false));
        assert!(is_limited(Some("Battery Power"), false));
        assert!(is_limited(Some("UPS Power"), false));
        assert!(is_limited(Some("AC Power"), true));
        // A Mac without any of this.
        assert!(!is_limited(None, false));
    }

    #[test]
    fn asking_works_here() {
        // Whatever it says, one of the three known answers.
        let known = ["AC Power", "Battery Power", "UPS Power"];
        assert!(source().is_none_or(|s| known.contains(&&*s)));
    }

    #[test]
    fn hears_of_sleep_and_waking() {
        let heard = Rc::new(Cell::new((0, 0)));
        let (a, b) = (heard.clone(), heard.clone());
        on_sleep(
            move || a.set((a.get().0 + 1, a.get().1)),
            move || b.set((b.get().0, b.get().1 + 1)),
        );
        pretend(true);
        assert_eq!(heard.get(), (1, 0));
        pretend(false);
        assert_eq!(heard.get(), (1, 1));
    }
}
