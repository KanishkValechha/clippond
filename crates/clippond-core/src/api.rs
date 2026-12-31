//! What a user interface sends to the engine and what it gets back. Everything
//! here can travel in memory or as JSON over the local control socket.
//!
//! Clip content never appears in anything serialised, with one exception:
//! [`LastClip::preview`] exists in memory only and is skipped by serde.

use crate::{identity::DeviceId, net::PathClass};
use clippond_clipboard::{Access, ClipId};
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    /// Opens the pairing window: a fresh QR link and six-digit code, renewed
    /// each time they expire until `StopPairing`.
    StartPairing,
    StopPairing,
    /// Pairs using the link from another device's QR code.
    PairWithLink {
        link: String,
    },
    /// Pairs with a nearby device by the code on its screen.
    /// `target` is a [`Nearby::key`], which can't be mistaken for anything else,
    /// or a plain `host:port` address.
    PairWithCode {
        target: String,
        code: String,
    },
    CancelPairing,
    /// `and_introduced` also removes every device that is only here because of
    /// this one.
    RemoveDevice {
        device: DeviceId,
        #[serde(default)]
        and_introduced: bool,
    },
    /// Fetches the last clip of a device after it was too old to apply itself.
    GetLastClip {
        device: DeviceId,
    },
    SetPaused {
        paused: bool,
    },
    /// None goes back to the computer's own name.
    SetName {
        name: Option<String>,
    },
    /// The user is looking. Check every device now.
    Probe,
    /// The network may have changed. Retry everything at once.
    NetworkChanged,
    WillSleep,
    DidWake,
    OnBattery {
        on_battery: bool,
    },
    DismissNotice {
        id: u64,
    },
    /// Say goodbye to every device and stop.
    Shutdown,
}

// Pairing links and codes must never reach a log by accident.
impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::StartPairing => "StartPairing",
            Self::StopPairing => "StopPairing",
            Self::PairWithLink { .. } => "PairWithLink",
            Self::PairWithCode { target, .. } => {
                return f
                    .debug_struct("PairWithCode")
                    .field("target", target)
                    .finish_non_exhaustive();
            }
            Self::CancelPairing => "CancelPairing",
            Self::RemoveDevice {
                device,
                and_introduced,
            } => {
                let mut s = f.debug_struct("RemoveDevice");
                return s
                    .field("device", device)
                    .field("and_introduced", and_introduced)
                    .finish();
            }
            Self::GetLastClip { device } => {
                return f
                    .debug_struct("GetLastClip")
                    .field("device", device)
                    .finish();
            }
            Self::SetPaused { paused } => {
                return f.debug_struct("SetPaused").field("paused", paused).finish();
            }
            Self::SetName { name } => {
                return f.debug_struct("SetName").field("name", name).finish();
            }
            Self::Probe => "Probe",
            Self::NetworkChanged => "NetworkChanged",
            Self::WillSleep => "WillSleep",
            Self::DidWake => "DidWake",
            Self::OnBattery { on_battery } => {
                return f
                    .debug_struct("OnBattery")
                    .field("on_battery", on_battery)
                    .finish();
            }
            Self::DismissNotice { id } => {
                return f.debug_struct("DismissNotice").field("id", id).finish();
            }
            Self::Shutdown => "Shutdown",
        };
        f.write_str(name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceState {
    /// It answered us recently. Never merely "the socket is open".
    Connected,
    /// An answer is overdue.
    Checking,
    /// Contact was lost moments ago, or this is the first attempt.
    Reconnecting,
    /// It said it was going to sleep.
    Asleep,
    NotReachable,
}

/// Why a device is not reachable. [`Device::reason`] says the same in full, and
/// this is for a screen that has room for a few words only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unreachable {
    NoAnswer,
    /// No address of it is known.
    NotFound,
    /// The computer answers, but Clippond doesn't run there.
    NotRunning,
    /// It said that it was quitting.
    Closed,
    /// Another device answers at its address.
    WrongDevice,
    /// The two versions don't understand each other.
    Version,
    NotTrusted,
}

/// What [`Device::reason`] says. `why` counts only for one that isn't reachable.
pub fn reason(state: DeviceState, why: Option<Unreachable>, name: &str) -> Option<String> {
    use Unreachable::*;
    Some(match (state, why.unwrap_or(NoAnswer)) {
        (DeviceState::Connected, _) => return None,
        (DeviceState::Checking, _) => format!("Waiting for {name} to answer."),
        (DeviceState::Reconnecting, _) => format!("Looking for {name}."),
        (DeviceState::Asleep, _) => format!("{name} is asleep."),
        (_, NoAnswer) => format!(
            "{name} isn't answering. It may be off or on another network. To sync from anywhere, \
             turn on Tailscale on both devices."
        ),
        (_, NotFound) => format!("{name} hasn't been found on this network yet."),
        (_, NotRunning) => format!("Clippond isn't running on {name}."),
        (_, Closed) => format!("Clippond was closed on {name}."),
        (_, WrongDevice) => format!("Another device is using {name}'s old address."),
        (_, Version) => format!("Update Clippond on this device and on {name}."),
        (_, NotTrusted) => format!("{name} no longer trusts this device. Pair them again."),
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: DeviceId,
    pub name: String,
    pub platform: String,
    pub state: DeviceState,
    /// One plain sentence when the state needs explaining.
    pub reason: Option<String>,
    /// Set when it is not reachable.
    #[serde(default)]
    pub why: Option<Unreachable>,
    pub path: Option<PathClass>,
    pub rtt_us: Option<u64>,
    /// When it last answered, in milliseconds since 1970 by this device's clock.
    /// While it is connected that is all the time, and this stands still.
    pub last_contact_ms: Option<u64>,
    pub paused: bool,
    /// It has a clip this device does not, too old to apply by itself.
    pub has_older_clip: bool,
    /// The device whose word brought it here, and None if it was paired on this
    /// device by hand. A device can also have introduced others through a third,
    /// and then this names the third.
    pub introduced_by: Option<DeviceId>,
    /// What `RemoveDevice` with `and_introduced` removes besides this one.
    #[serde(default)]
    pub introduced: Vec<DeviceId>,
    /// Of Clippond there, when it last connected. None if it hasn't since we
    /// started, or if it is too old to say.
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    /// Not connected. It will get the clip if it returns within five minutes.
    Waiting,
    Sending {
        sent: u64,
        total: u64,
    },
    /// It has all the content and the hash matches.
    Received,
    /// Its system clipboard accepted it.
    OnClipboard,
    /// No answer in time. Still trying.
    Retrying,
    /// It has something newer, is paused, or could not take it.
    Refused {
        reason: RefusedBecause,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusedBecause {
    Newer,
    Paused,
    TooLarge,
    TooOld,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipKind {
    Text,
    Link,
    Image,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct LastClip {
    pub id: ClipId,
    pub kind: ClipKind,
    pub size: u64,
    /// Pixels, for images.
    pub dimensions: Option<(u32, u32)>,
    /// None when it was copied on this device.
    pub from: Option<DeviceId>,
    pub at_ms: u64,
    pub deliveries: Vec<(DeviceId, Delivery)>,
    /// The start of a text clip as one line, without hidden characters. For this
    /// device's own screen only.
    #[serde(skip)]
    pub preview: Option<String>,
}

impl fmt::Debug for LastClip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LastClip")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("size", &self.size)
            .field("from", &self.from)
            .field("deliveries", &self.deliveries)
            .finish_non_exhaustive()
    }
}

/// Shown on screen while the pairing window is open.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct PairingOffer {
    /// What the QR code holds.
    pub link: String,
    /// None after three wrong codes, until `StartPairing` is sent again.
    pub code: Option<String>,
    pub expires_at_ms: u64,
}

impl fmt::Debug for PairingOffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairingOffer")
            .field("has_code", &self.code.is_some())
            .field("expires_at_ms", &self.expires_at_ms)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "step")]
pub enum PairingAttempt {
    Connecting,
    Paired { device: DeviceId, name: String },
    Failed { why: PairingError },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairingError {
    BadLink,
    /// The link or code is past its two minutes.
    Expired,
    WrongCode,
    TooManyTries,
    /// The other device is not showing its pairing screen, or is busy.
    NotReady,
    Unreachable,
    /// The device that answered is not the one in the QR code.
    WrongDevice,
    /// The link belongs to this device.
    ThisDevice,
    NeedsUpdate,
    /// One of the two already has as many devices as it can hold.
    TooManyDevices,
}

/// A device on this network with its pairing window open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Nearby {
    pub key: String,
    pub name: String,
    pub platform: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub id: u64,
    pub at_ms: u64,
    pub kind: NoticeKind,
    /// How many more devices the same one added or removed. `kind` names only
    /// the last of them.
    #[serde(default)]
    pub others: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum NoticeKind {
    /// `by` is the device that introduced it, or None when paired here.
    /// Offer Undo, which is `RemoveDevice`. Names change, so go by the IDs.
    DeviceAdded {
        device: DeviceId,
        name: String,
        by: Option<String>,
        #[serde(default)]
        by_id: Option<DeviceId>,
    },
    DeviceRemoved {
        device: DeviceId,
        name: String,
        by: Option<String>,
        #[serde(default)]
        by_id: Option<DeviceId>,
    },
    /// Another device removed this one. Every pairing here is gone.
    RemovedByOther { name: String },
    /// The disk refused the settings or the device list, so a restart now would
    /// lose the latest changes. Goes away by itself once saving works.
    NotSaved,
    /// Something copied here was not sent.
    NotSent { why: NotSent },
    /// The clipboard broke down while reading or writing. The next copy is tried
    /// as if nothing had happened.
    ClipboardFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotSent {
    TooLarge,
    Files,
    /// The app that owns the data did not answer within two seconds.
    AppDidNotAnswer,
    /// Another tool keeps rewriting the clipboard.
    RewriteLoop,
}

/// Everything a screen needs, always complete and never a difference.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub me: DeviceId,
    pub name: String,
    pub paused: bool,
    pub clipboard: Access,
    /// None if listening failed, so nobody can connect to this device.
    pub port: Option<u16>,
    /// The system keeps us off the local network. macOS does until the user has
    /// allowed it.
    #[serde(default)]
    pub network_refused: bool,
    pub devices: Vec<Device>,
    pub last: Option<LastClip>,
    pub pairing: Option<PairingOffer>,
    /// The attempt this device started, by link or by code.
    pub attempt: Option<PairingAttempt>,
    pub nearby: Vec<Nearby>,
    pub notices: Vec<Notice>,
}

/// Points in a clip's life, for measuring speed. Never holds content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// The clipboard backend reported a change.
    Noticed,
    /// Read, hashed and stamped.
    Read,
    /// Handed to a connection.
    Sent,
    /// All content arrived and matched.
    Received,
    /// On the system clipboard.
    Written,
    /// The sender heard that it was written.
    Confirmed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Trace {
        clip: ClipId,
        stage: Stage,
        peer: Option<DeviceId>,
        at_ns: u64,
    },
    DeviceState {
        device: DeviceId,
        state: DeviceState,
        at_ns: u64,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_holds_no_secrets() {
        let secret = "s3cret".to_string();
        let offer = PairingOffer {
            link: secret.clone(),
            code: Some(secret.clone()),
            expires_at_ms: 1,
        };
        let last = LastClip {
            id: ClipId([1; 16]),
            kind: ClipKind::Text,
            size: 6,
            dimensions: None,
            from: None,
            at_ms: 1,
            deliveries: Vec::new(),
            preview: Some(secret.clone()),
        };
        let all = format!(
            "{:?} {:?} {offer:?} {last:?}",
            Command::PairWithLink {
                link: secret.clone()
            },
            Command::PairWithCode {
                target: "here".into(),
                code: secret.clone()
            },
        );
        assert!(!all.contains(&secret), "{all}");
    }
}
