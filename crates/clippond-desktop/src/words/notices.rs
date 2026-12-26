//! What the user should know, and what went wrong.

use super::{computer, quoted, sentence};
use clippond_clipboard::Access;
use clippond_core::api::{Device, DeviceState, NotSent, Notice, NoticeKind, PairingError, View};

/// What keeps things from working and has to do with this computer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Problem {
    NoPort,
    NetworkRefused,
    NoAccess,
    NoClipboard,
}

impl Problem {
    pub fn all(v: &View) -> Vec<Problem> {
        // While something is connected there is nothing to explain.
        let connected = |d: &Device| d.state == DeviceState::Connected;
        let clipboard = match &v.clipboard {
            Access::Allowed => None,
            Access::NeedsUser | Access::Denied => Some(Self::NoAccess),
            Access::Unsupported(_) => Some(Self::NoClipboard),
        };
        [
            v.port.is_none().then_some(Self::NoPort),
            (v.network_refused && !v.devices.iter().any(connected)).then_some(Self::NetworkRefused),
            clipboard,
        ]
        .into_iter()
        .flatten()
        .collect()
    }
    pub fn id(self) -> &'static str {
        match self {
            Self::NoPort => "no-port",
            Self::NetworkRefused => "no-network",
            Self::NoAccess => "no-access",
            Self::NoClipboard => "no-clipboard",
        }
    }
    pub fn words(self) -> &'static str {
        match self {
            Self::NoPort => concat!(
                "Other devices can't reach this ",
                computer!(),
                ". Quit Clippond and open it again."
            ),
            Self::NetworkRefused => NETWORK_REFUSED,
            Self::NoAccess => {
                "macOS doesn't let Clippond read what you copy. Set it to “Always Allow” \
                 in System Settings."
            }
            Self::NoClipboard => NO_CLIPBOARD,
        }
    }
}

/// Nobody can tell whether macOS has asked already.
#[cfg(target_os = "macos")]
const NETWORK_REFUSED: &str = "Clippond can't use your local network. If macOS asks, allow it. \
                               Otherwise turn it on under Privacy & Security, Local Network.";
#[cfg(not(target_os = "macos"))]
const NETWORK_REFUSED: &str = "This network doesn't let Clippond look for other devices. \
                               A firewall may be in the way.";

#[cfg(target_os = "macos")]
const NO_CLIPBOARD: &str = "The clipboard can't be read right now. Still trying.";
/// For good, as far as anyone knows: the desktop has no way to do it.
#[cfg(not(target_os = "macos"))]
const NO_CLIPBOARD: &str = "This desktop doesn't let Clippond use the clipboard, so nothing is \
                            synced here. It works on Hyprland and Sway.";

pub fn pairing_error(e: PairingError) -> &'static str {
    match e {
        PairingError::BadLink => "That is not a Clippond link.",
        PairingError::Expired => "That link or code has expired. Use the one shown now.",
        PairingError::WrongCode => "That code is wrong. Check the other screen and try again.",
        PairingError::TooManyTries => {
            "Too many wrong codes. Show a new code on the other device, then enter that one."
        }
        PairingError::NotReady => "Open the pairing screen on the other device, then try again.",
        PairingError::Unreachable => {
            "Can't reach that device. Check that both are on the same network. If they are, a \
             firewall on that device may be blocking Clippond."
        }
        PairingError::WrongDevice => "Another device answered. Scan or copy the link again.",
        PairingError::ThisDevice => concat!("That link belongs to this ", computer!(), "."),
        PairingError::NeedsUpdate => "Update Clippond on both devices, then try again.",
        PairingError::TooManyDevices => {
            "One of the two has no room for another device. Remove one there first."
        }
    }
}

pub fn notice(n: &Notice) -> String {
    let more = match n.others {
        0 => String::new(),
        1 => " One more like it.".into(),
        n => format!(" {n} more like it."),
    };
    let text = match &n.kind {
        NoticeKind::DeviceAdded { name, by: None, .. } => {
            let name = quoted(name);
            format!("Paired with {name}. Copy something on either device.")
        }
        NoticeKind::DeviceAdded {
            name, by: Some(by), ..
        } => {
            let (name, by) = (quoted(name), quoted(by));
            format!("{by} added {name}. If that wasn't you, remove {by} here too.")
        }
        NoticeKind::DeviceRemoved { name, by: None, .. } => {
            format!("{} was removed.", quoted(name))
        }
        NoticeKind::DeviceRemoved {
            name, by: Some(by), ..
        } => {
            let (name, by) = (quoted(name), quoted(by));
            format!("{by} removed {name}. If that wasn't you, remove {by} here too.")
        }
        NoticeKind::RemovedByOther { name } => {
            format!(
                concat!("{} removed this ", computer!(), ". Pair again to go on."),
                quoted(name)
            )
        }
        NoticeKind::NotSaved => {
            "Can't save to the disk. Make some room, or a restart loses the latest changes.".into()
        }
        NoticeKind::NotSent { why } => match why {
            NotSent::TooLarge => "Not sent: it is over 50 MB.",
            NotSent::Files => concat!("Not sent: files stay on this ", computer!(), " for now."),
            NotSent::AppDidNotAnswer => {
                "Not sent: the app you copied from didn't answer. Copy it again."
            }
            NotSent::RewriteLoop => {
                "Not sent: another app keeps rewriting the clipboard. Copy it again."
            }
        }
        .into(),
        NoticeKind::ClipboardFailed => "The clipboard failed once. Copy again.".into(),
    };
    sentence(text + &more)
}
