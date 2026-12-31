//! Who is there, and how things stand with them.

use super::{Problem, computer, quoted, sentence};
use clippond_core::{
    api::{Device, DeviceState, Unreachable, View},
    net::PathClass,
};

pub fn state(s: DeviceState) -> &'static str {
    match s {
        DeviceState::Connected => "Connected",
        DeviceState::Checking => "Checking",
        DeviceState::Reconnecting => "Reconnecting",
        DeviceState::Asleep => "Asleep",
        DeviceState::NotReachable => "Not reachable",
    }
}

/// How long ago, in the largest unit that says enough.
pub(super) fn ago(then_ms: u64, now_ms: u64) -> String {
    let s = now_ms.saturating_sub(then_ms) / 1000;
    let (n, unit) = match s {
        0..60 => return "just now".into(),
        60..3600 => (s / 60, "minute"),
        3600..86_400 => (s / 3600, "hour"),
        _ => (s / 86_400, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

/// The second line of a device. Its name and state stand above it already.
pub fn device_line(d: &Device, now_ms: u64) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let last = last_answer(d, now_ms);
    match (d.state, d.why) {
        (DeviceState::Connected | DeviceState::Checking, _) => {
            parts.push(&d.platform);
            parts.extend(d.path.map(path));
        }
        (DeviceState::NotReachable, Some(why)) => parts.push(match why {
            Unreachable::NoAnswer => &last,
            Unreachable::NotFound => "Not found on this network yet",
            Unreachable::NotRunning => "Clippond isn't running there",
            Unreachable::Closed => "Closed on that device",
            Unreachable::WrongDevice => "Another device has its address",
            Unreachable::Version => "One of the two needs an update",
            Unreachable::NotTrusted => concat!("No longer trusts this ", computer!()),
        }),
        _ => parts.push(&last),
    }
    if d.paused {
        parts.push("paused there");
    }
    parts.retain(|p| !p.is_empty());
    parts.join(" · ")
}

/// What an opened row says besides, one sentence or fact each. For one that can't
/// be reached that is what to do, as the row says why.
pub fn device_detail(d: &Device, all: &[Device], now_ms: u64) -> Vec<String> {
    let mut lines = Vec::new();
    if let (DeviceState::NotReachable, Some(why)) = (d.state, d.why) {
        lines.push(match why {
            Unreachable::NoAnswer => {
                "It may be off or on another network. To sync from anywhere, turn on Tailscale \
                 on both devices."
                    .into()
            }
            Unreachable::NotFound => "Open Clippond there, on the same network.".into(),
            Unreachable::NotRunning | Unreachable::Closed => "Open it there to go on.".into(),
            Unreachable::WrongDevice => {
                "It is found again once both are on the same network.".into()
            }
            Unreachable::Version => "Update Clippond on both devices.".into(),
            Unreachable::NotTrusted => "Remove it here, then pair the two again.".into(),
        });
    }
    if !matches!(d.state, DeviceState::Connected | DeviceState::Checking) {
        let last = last_answer(d, now_ms);
        if last != device_line(d, now_ms) {
            lines.push(last);
        }
        lines.push(d.platform.clone());
    }
    lines.push(match d.introduced_by {
        None => concat!("Paired on this ", computer!()).into(),
        Some(by) => match all.iter().find(|o| o.id == by) {
            Some(by) => sentence(format!("Added by {}", quoted(&by.name))),
            None => "Added by another device".into(),
        },
    });
    lines.push(match &d.version {
        Some(version) => format!("Clippond {version}"),
        // It would have said so otherwise.
        None if d.state == DeviceState::Connected => "Clippond 0.1.1 or older".into(),
        None => String::new(),
    });
    if d.has_older_clip {
        lines.push("Has a clip from earlier that isn't here".into());
    }
    lines.retain(|l| !l.is_empty());
    lines
}

fn path(p: PathClass) -> &'static str {
    match p {
        PathClass::Lan => "this network",
        PathClass::Vpn => "VPN",
    }
}

fn last_answer(d: &Device, now_ms: u64) -> String {
    match d.last_contact_ms {
        Some(t) => format!("Last answered {}", ago(t, now_ms)),
        None => "Not connected yet".into(),
    }
}

/// What the menu bar icon says for itself. Someone who never opens the popup
/// should hear of trouble as well, and of a `new` version.
pub fn icon(v: &View, new: Option<&str>) -> String {
    let mut all = summary(v);
    let problems = Problem::all(v).into_iter().map(|p| p.words().to_string());
    let new = new.map(|v| format!("Clippond {v} is out."));
    for more in problems.chain(new) {
        if !all.ends_with('.') {
            all.push('.');
        }
        all.push(' ');
        all.push_str(&more);
    }
    all
}

/// The line under the title. It must not claim more than the devices do.
pub fn summary(v: &View) -> String {
    if v.paused {
        return "Paused. Nothing is sent or received.".into();
    }
    let connected: Vec<_> = v
        .devices
        .iter()
        .filter(|d| d.state == DeviceState::Connected)
        .collect();
    sentence(match (connected.as_slice(), v.devices.len()) {
        (_, 0) => "No devices yet".into(),
        ([], 1) => format!("{} is not connected", quoted(&v.devices[0].name)),
        ([], _) => "No device is connected".into(),
        ([one], _) => format!("Connected to {}", quoted(&one.name)),
        (many, _) => format!("Connected to {} devices", many.len()),
    })
}
