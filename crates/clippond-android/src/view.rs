//! The engine's own types, declared once more for UniFFI. If one changes in the
//! core, this stops compiling. `View` and `LastClip` are ours, because UniFFI
//! knows no tuples.

use clippond_clipboard::ClipId;
use clippond_core::{
    api::{
        self, ClipKind, Delivery, Device, DeviceState, NotSent, Notice, NoticeKind, PairingAttempt,
        PairingError, RefusedBecause, Unreachable,
    },
    identity::DeviceId,
    net::PathClass,
};
use std::collections::HashMap;

uniffi::custom_type!(DeviceId, String, {
    remote,
    lower: |id| id.to_text(),
    try_lift: |s| DeviceId::from_text(&s).ok_or_else(|| uniffi::deps::anyhow::anyhow!("not a device id")),
});
uniffi::custom_type!(ClipId, String, {
    remote,
    lower: |id| id.to_hex(),
    try_lift: |s| ClipId::from_hex(&s).ok_or_else(|| uniffi::deps::anyhow::anyhow!("not a clip id")),
});

/// Everything a screen needs, always complete.
#[derive(Clone, PartialEq, uniffi::Record)]
pub struct View {
    pub name: String,
    pub paused: bool,
    /// None if other devices can't connect to this one.
    pub port: Option<u16>,
    pub devices: Vec<Device>,
    pub last: Option<LastClip>,
    pub attempt: Option<PairingAttempt>,
    pub notices: Vec<Notice>,
}

#[derive(Clone, PartialEq, uniffi::Record)]
pub struct LastClip {
    /// The marker of the clip, if it was written to the clipboard here.
    pub id: ClipId,
    pub kind: ClipKind,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// None when it was copied on this phone.
    pub from: Option<DeviceId>,
    pub deliveries: HashMap<DeviceId, Delivery>,
    /// The start of a text. Never log it.
    pub preview: Option<String>,
}

impl From<&api::View> for View {
    fn from(v: &api::View) -> Self {
        Self {
            name: v.name.clone(),
            paused: v.paused,
            port: v.port,
            devices: v.devices.clone(),
            last: v.last.as_ref().map(LastClip::from),
            attempt: v.attempt.clone(),
            notices: v.notices.clone(),
        }
    }
}

impl From<&api::LastClip> for LastClip {
    fn from(c: &api::LastClip) -> Self {
        Self {
            id: c.id,
            kind: c.kind,
            width: c.dimensions.map(|d| d.0),
            height: c.dimensions.map(|d| d.1),
            from: c.from,
            deliveries: c.deliveries.iter().copied().collect(),
            preview: c.preview.clone(),
        }
    }
}

#[uniffi::remote(Enum)]
pub enum DeviceState {
    Connected,
    Checking,
    Reconnecting,
    Asleep,
    NotReachable,
}

#[uniffi::remote(Enum)]
pub enum Unreachable {
    NoAnswer,
    NotFound,
    NotRunning,
    Closed,
    WrongDevice,
    Version,
    NotTrusted,
}

#[uniffi::remote(Enum)]
pub enum PathClass {
    Lan,
    Vpn,
}

#[uniffi::remote(Record)]
pub struct Device {
    pub id: DeviceId,
    pub name: String,
    pub platform: String,
    pub state: DeviceState,
    pub reason: Option<String>,
    pub why: Option<Unreachable>,
    pub path: Option<PathClass>,
    pub rtt_us: Option<u64>,
    pub last_contact_ms: Option<u64>,
    pub paused: bool,
    pub has_older_clip: bool,
    pub introduced_by: Option<DeviceId>,
    pub introduced: Vec<DeviceId>,
    pub version: Option<String>,
}

#[uniffi::remote(Enum)]
pub enum Delivery {
    Waiting,
    Sending { sent: u64, total: u64 },
    Received,
    OnClipboard,
    Retrying,
    Refused { reason: RefusedBecause },
}

#[uniffi::remote(Enum)]
pub enum RefusedBecause {
    Newer,
    Paused,
    TooLarge,
    TooOld,
    Failed,
}

#[uniffi::remote(Enum)]
pub enum ClipKind {
    Text,
    Link,
    Image,
}

#[uniffi::remote(Enum)]
pub enum PairingAttempt {
    Connecting,
    Paired { device: DeviceId, name: String },
    Failed { why: PairingError },
}

#[uniffi::remote(Enum)]
pub enum PairingError {
    BadLink,
    Expired,
    WrongCode,
    TooManyTries,
    NotReady,
    Unreachable,
    WrongDevice,
    ThisDevice,
    NeedsUpdate,
    TooManyDevices,
}

#[uniffi::remote(Record)]
pub struct Notice {
    pub id: u64,
    pub at_ms: u64,
    pub kind: NoticeKind,
    pub others: u32,
}

#[uniffi::remote(Enum)]
pub enum NoticeKind {
    DeviceAdded {
        device: DeviceId,
        name: String,
        by: Option<String>,
        by_id: Option<DeviceId>,
    },
    DeviceRemoved {
        device: DeviceId,
        name: String,
        by: Option<String>,
        by_id: Option<DeviceId>,
    },
    RemovedByOther {
        name: String,
    },
    NotSaved,
    NotSent {
        why: NotSent,
    },
    ClipboardFailed,
}

#[uniffi::remote(Enum)]
pub enum NotSent {
    TooLarge,
    Files,
    AppDidNotAnswer,
    RewriteLoop,
}
