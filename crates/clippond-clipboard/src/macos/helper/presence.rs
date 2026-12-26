//! Whether anybody is at the computer. If not, there is no point in looking.

use super::{Helper, User, ms, send, with_helper};
use crate::macos::{now, wire::News};
use crate::*;
use block2::RcBlock;
use objc2_app_kit::{
    NSWorkspaceDidActivateApplicationNotification, NSWorkspaceDidWakeNotification,
    NSWorkspaceScreensDidSleepNotification, NSWorkspaceScreensDidWakeNotification,
    NSWorkspaceSessionDidBecomeActiveNotification, NSWorkspaceSessionDidResignActiveNotification,
    NSWorkspaceWillSleepNotification,
};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString, CFType};
use objc2_core_graphics::{CGDisplayIsAsleep, CGMainDisplayID, CGSessionCopyCurrentDictionary};
use objc2_foundation::{NSNotificationCenter, NSString, ns_string};
use std::ptr::NonNull;

/// While nobody is there, in case the system forgets to say they are back.
pub(super) const RESTING_INTERVAL: Duration = ms(30_000);

/// How often to ask whether anybody is there, once no key is being pressed.
pub(super) const PRESENCE_INTERVAL: Duration = ms(10_000);

pub(super) fn watch_the_user(user: &User) {
    let on = |center: &NSNotificationCenter, name: &NSString, f: fn(&mut Helper)| {
        let block = RcBlock::new(move |_: NonNull<_>| with_helper(f));
        // SAFETY: the block takes what the system passes, and runs on this
        // thread. The observer is meant to last as long as the process.
        unsafe {
            std::mem::forget(center.addObserverForName_object_queue_usingBlock(
                Some(name),
                None,
                None,
                &block,
            ));
        }
    };
    // SAFETY: these constants are always there.
    unsafe {
        // People often copy and then switch.
        on(
            &user.workspace,
            NSWorkspaceDidActivateApplicationNotification,
            Helper::app_switched,
        );
        for gone in [
            NSWorkspaceWillSleepNotification,
            NSWorkspaceScreensDidSleepNotification,
            NSWorkspaceSessionDidResignActiveNotification,
        ] {
            on(&user.workspace, gone, Helper::rest);
        }
        for back in [
            NSWorkspaceDidWakeNotification,
            NSWorkspaceScreensDidWakeNotification,
            NSWorkspaceSessionDidBecomeActiveNotification,
        ] {
            on(&user.workspace, back, Helper::wake);
        }
    }
    on(
        &user.system,
        ns_string!("com.apple.screenIsLocked"),
        Helper::rest,
    );
    on(
        &user.system,
        ns_string!("com.apple.screenIsUnlocked"),
        Helper::wake,
    );
}

/// Whether the screen is locked or dark, or belongs to another user.
pub fn nobody_there() -> bool {
    // None means there is no screen at all, as over SSH.
    CGDisplayIsAsleep(CGMainDisplayID())
        || CGSessionCopyCurrentDictionary().is_none_or(|s| is_locked_or_hidden(&s))
}

pub(super) fn is_locked_or_hidden(session: &CFDictionary) -> bool {
    // SAFETY: the system documents text as keys, and any value is a CFType.
    let session = unsafe { session.cast_unchecked::<CFString, CFType>() };
    let is = |key| {
        let value = session.get(&CFString::from_static_str(key));
        value
            .and_then(|v| v.downcast::<CFBoolean>().ok())
            .map(|b| b.as_bool())
    };
    is("CGSSessionScreenIsLocked") == Some(true) || is("kCGSSessionOnConsoleKey") == Some(false)
}

impl Helper {
    /// True if there is no point in looking.
    pub(super) fn check_presence(&mut self, t: Duration) -> bool {
        let due = t >= self.presence_checked + PRESENCE_INTERVAL
            && (self.setup.user.input)().since_any > PRESENCE_INTERVAL;
        if self.resting || due {
            self.presence_checked = t;
            self.set_resting((self.setup.user.away)());
        }
        self.resting
    }

    fn set_resting(&mut self, resting: bool) {
        if std::mem::replace(&mut self.resting, resting) != resting {
            send(News::Resting(resting.then_some(self.start.last_look)));
        }
    }

    fn rest(&mut self) {
        if self.setup.every.is_some() {
            return;
        }
        self.set_resting(true);
        // Often this comes a moment before the system itself says that nobody is
        // there, so don't ask it right away.
        if self.next_look.is_some() && self.pending.is_none() && self.late_writes.is_empty() {
            self.next_look = Some(now() + RESTING_INTERVAL);
            self.set_alarm();
        }
    }

    fn wake(&mut self) {
        self.set_resting(false);
        self.presence_checked = now();
        self.look_soon();
        self.turn();
    }

    fn app_switched(&mut self) {
        if self.start.activity == Activity::Active && !self.resting {
            self.look_soon();
            self.turn();
        }
    }
}
