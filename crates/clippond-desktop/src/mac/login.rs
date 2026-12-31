//! Open at login, and the pages of System Settings. This is the only place that
//! names `SMAppService`, and tests/clipboard.rs sees to it.

use crate::{
    options::{ClipboardChoice, Options},
    system::{AtLogin, SettingsPage, System},
};
use clippond_clipboard::macos::MacClipboard;
use objc2::{msg_send, rc::Retained};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{
    NSAppleEventDescriptor, NSAppleEventManager, NSBundle, NSHomeDirectory, NSString, NSURL,
};
use objc2_service_management::{SMAppService, SMAppServiceStatus};
use std::{path::Path, sync::Arc};

pub struct RealSystem(Option<Arc<MacClipboard>>);

impl RealSystem {
    /// None unless this runs with the clipboard that people use.
    pub fn new(choice: &ClipboardChoice, clipboard: Option<Arc<MacClipboard>>) -> Option<Self> {
        (*choice == ClipboardChoice::Real).then_some(Self(clipboard))
    }
}

const MOVE_IT: &str = "Move Clippond to the Applications folder first.";

/// macOS remembers where the app was, so one that is about to be moved, or that
/// runs from a disk image, would not open.
fn is_installed(app: &Path, home: &Path) -> bool {
    app.extension().is_some_and(|e| e == "app")
        && (app.starts_with("/Applications") || app.starts_with(home.join("Applications")))
}

impl System for RealSystem {
    fn at_login(&self) -> AtLogin {
        // SAFETY: no preconditions, and macOS 13 has it.
        let status = unsafe { SMAppService::mainAppService().status() };
        let app = NSBundle::mainBundle().bundlePath().to_string();
        let home = NSHomeDirectory().to_string();
        match status {
            SMAppServiceStatus::Enabled => AtLogin::On,
            SMAppServiceStatus::RequiresApproval => AtLogin::NeedsApproval,
            _ if !is_installed(app.as_ref(), home.as_ref()) => AtLogin::Unavailable(MOVE_IT),
            // Also what it says of an app that has never been registered.
            _ => AtLogin::Off,
        }
    }

    fn set_at_login(&self, on: bool) -> Result<(), &'static str> {
        if let (true, AtLogin::Unavailable(why)) = (on, self.at_login()) {
            return Err(why);
        }
        // SAFETY: as above.
        let done = unsafe {
            let app = SMAppService::mainAppService();
            if on {
                app.registerAndReturnError()
            } else {
                app.unregisterAndReturnError()
            }
        };
        // It also fails if nothing had to change, or if the user must allow it.
        match (done, self.at_login()) {
            (Ok(()), _) | (Err(_), AtLogin::NeedsApproval) => Ok(()),
            (Err(_), now) if (now == AtLogin::On) == on => Ok(()),
            _ => Err("macOS didn't accept that. Try it in System Settings, General, Login Items."),
        }
    }

    fn open_settings(&self, page: SettingsPage) {
        let page = match page {
            SettingsPage::LoginItems => {
                // SAFETY: as above.
                return unsafe { SMAppService::openSystemSettingsLoginItems() };
            }
            // There is no public name for this page. If macOS doesn't know this
            // one, it opens Privacy & Security, where the page is.
            SettingsPage::LocalNetwork => "Privacy_LocalNetwork",
            SettingsPage::Clipboard => "Privacy_Pasteboard",
        };
        let url = format!("x-apple.systempreferences:com.apple.preference.security?{page}");
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(&url)) {
            NSWorkspace::sharedWorkspace().openURL(&url);
        }
    }

    fn ask_for_clipboard(&self) {
        if let Some(c) = &self.0 {
            c.ask_for_access();
        }
    }

    fn watch_clipboard(&self, on: bool) {
        if let Some(c) = &self.0 {
            c.watch_access(on);
        }
    }
}

const fn code(name: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*name)
}

/// Only while the app is being launched, which is when that event is there.
pub fn launched_at_login(o: &Options) -> bool {
    let event = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent();
    o.at_login || event.is_some_and(|e| is_login(&e))
}

/// `kAEOpenApplication` with `keyAELaunchedAsLogInItem` in `keyAEPropData`.
fn is_login(event: &NSAppleEventDescriptor) -> bool {
    // SAFETY: AppKit's own signatures. objc2 has them only with one more crate.
    let (id, how): (u32, Option<Retained<NSAppleEventDescriptor>>) = unsafe {
        (
            msg_send![event, eventID],
            msg_send![event, paramDescriptorForKeyword: code(b"prdt")],
        )
    };
    id == code(b"oapp") && how.is_some_and(|d| d.enumCodeValue() == code(b"lgit"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_from_a_folder_it_stays_in() {
        let home = Path::new("/Users/me");
        for (app, fine) in [
            ("/Applications/Clippond.app", true),
            ("/Applications/Tools/Clippond.app", true),
            ("/Users/me/Applications/Clippond.app", true),
            ("/Users/me/Downloads/Clippond.app", false),
            ("/Volumes/Clippond/Clippond.app", false),
            (
                "/private/var/folders/x/AppTranslocation/y/d/Clippond.app",
                false,
            ),
            // Started without its bundle.
            ("/Applications", false),
        ] {
            assert_eq!(is_installed(app.as_ref(), home), fine, "{app}");
        }
    }

    /// Made here and never sent.
    #[test]
    fn a_login_is_told_from_other_launches() {
        let event = |id: &[u8; 4], how: Option<&[u8; 4]>| {
            let none: Option<&NSAppleEventDescriptor> = None;
            // SAFETY: Foundation's own signatures. -1 has it make up a number.
            unsafe {
                let e: Retained<NSAppleEventDescriptor> = msg_send![
                    objc2::class!(NSAppleEventDescriptor),
                    appleEventWithEventClass: code(b"aevt"),
                    eventID: code(id),
                    targetDescriptor: none,
                    returnID: -1_i16,
                    transactionID: 0_i32
                ];
                if let Some(how) = how {
                    let how = NSAppleEventDescriptor::descriptorWithEnumCode(code(how));
                    let _: () = msg_send![&e, setParamDescriptor: &*how, forKeyword: code(b"prdt")];
                }
                e
            }
        };
        assert!(is_login(&event(b"oapp", Some(b"lgit"))));
        assert!(!is_login(&event(b"oapp", None)));
        assert!(!is_login(&event(b"oapp", Some(b"svit"))));
        assert!(!is_login(&event(b"rapp", Some(b"lgit"))));
        assert!(!launched_at_login(&Options::default()));
    }
}
