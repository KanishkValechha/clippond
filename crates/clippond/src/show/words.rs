//! Everything the engine reports, in plain words.

use clippond_clipboard::Access;
use clippond_core::{
    api::{
        ClipKind, Delivery, Device, DeviceState, LastClip, NotSent, NoticeKind, PairingError,
        RefusedBecause, View,
    },
    identity::DeviceId,
    net::PathClass,
};

/// None if there is nothing to say.
pub fn clipboard(a: &Access) -> Option<String> {
    Some(match a {
        Access::Allowed => return None,
        Access::NeedsUser => {
            "Copies made here are not sent, because this computer wants you to allow Clippond to \
             read the clipboard first."
                .into()
        }
        Access::Denied => {
            "Copies made here are not sent, because this computer does not let Clippond read the \
             clipboard."
                .into()
        }
        Access::Unsupported(why) => format!("The clipboard can't be used here: {why}"),
    })
}

pub fn last_answer(at_ms: Option<u64>, now_ms: u64) -> String {
    let Some(at) = at_ms else {
        return "It has not answered since Clippond started.".into();
    };
    let s = now_ms.saturating_sub(at) / 1000;
    let (n, unit) = match s {
        0..60 => (s, "second"),
        60..3600 => (s / 60, "minute"),
        3600..86_400 => (s / 3600, "hour"),
        _ => (s / 86_400, "day"),
    };
    format!(
        "It last answered {n} {unit}{} ago.",
        if n == 1 { "" } else { "s" }
    )
}

pub fn state(d: &Device) -> String {
    let mut s = match d.state {
        DeviceState::Connected => "Connected",
        DeviceState::Checking => "Checking",
        DeviceState::Reconnecting => "Reconnecting",
        DeviceState::Asleep => "Asleep",
        DeviceState::NotReachable => "Not reachable",
    }
    .to_string();
    if d.state == DeviceState::Connected {
        match d.path {
            Some(PathClass::Lan) => s += " on this network",
            Some(PathClass::Vpn) => s += " over VPN",
            None => {}
        }
        if let Some(us) = d.rtt_us {
            s += &format!(", {:.1} ms away", us as f64 / 1000.0);
        }
    }
    if d.paused {
        s += ", paused";
    }
    s
}

pub fn name_of(v: &View, id: &DeviceId) -> String {
    let known = v.devices.iter().find(|d| d.id == *id);
    known.map_or_else(|| "a device no longer paired".into(), |d| d.name.clone())
}

pub fn clip(l: &LastClip, v: &View) -> String {
    let kind = match (l.kind, l.dimensions) {
        (ClipKind::Text, _) => "text".into(),
        (ClipKind::Link, _) => "a link".into(),
        (ClipKind::Image, Some((w, h))) => format!("an image of {w} by {h}"),
        (ClipKind::Image, None) => "an image".into(),
    };
    let from = match &l.from {
        Some(id) => format!("from {}", name_of(v, id)),
        None => "copied here".into(),
    };
    format!("{kind}, {}, {from}", size(l.size))
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1000 => format!("{bytes} bytes"),
        1000..1_000_000 => format!("{:.0} KB", bytes as f64 / 1e3),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

pub fn delivery(d: Delivery) -> String {
    match d {
        Delivery::Waiting => "will get it if it is back within five minutes".into(),
        Delivery::Sending { sent, total } => {
            format!("sending, {}%", (sent * 100).checked_div(total).unwrap_or(0))
        }
        Delivery::Received => "received".into(),
        Delivery::OnClipboard => "on its clipboard".into(),
        Delivery::Retrying => "no answer yet, still trying".into(),
        Delivery::Refused { reason } => match reason {
            RefusedBecause::Newer => "it has something newer",
            RefusedBecause::Paused => "it is paused",
            RefusedBecause::TooLarge => "too large for it",
            RefusedBecause::TooOld => "too old to bring over by itself",
            RefusedBecause::Failed => "it could not take it",
        }
        .into(),
    }
}

pub fn notice(n: &NoticeKind) -> String {
    let by = |by: &Option<String>| by.as_ref().map(|b| format!(" by {b}")).unwrap_or_default();
    match n {
        NoticeKind::DeviceAdded { name, by: b, .. } => format!("{name} was added{}.", by(b)),
        NoticeKind::DeviceRemoved { name, by: b, .. } => format!("{name} was removed{}.", by(b)),
        NoticeKind::RemovedByOther { name } => {
            format!("{name} removed this device, so it is no longer paired with anything.")
        }
        NoticeKind::NotSaved => {
            "The disk refused the latest changes. Restarting now would lose them.".into()
        }
        NoticeKind::ClipboardFailed => {
            "The clipboard could not be used just now. Copy again if something is missing.".into()
        }
        NoticeKind::NotSent { why } => match why {
            NotSent::TooLarge => "The last copy was not sent. It is over 50 MB.",
            NotSent::Files => "The last copy was not sent. Files don't sync yet.",
            NotSent::AppDidNotAnswer => {
                "The last copy was not sent. The app it came from did not hand it over."
            }
            NotSent::RewriteLoop => {
                "The last copy was not sent. Another program keeps rewriting the clipboard."
            }
        }
        .into(),
    }
}

pub fn pairing_error(e: PairingError) -> &'static str {
    match e {
        PairingError::BadLink => "That is not a Clippond link.",
        PairingError::Expired => "That link or code is too old. Get a new one.",
        PairingError::WrongCode => "Wrong code.",
        PairingError::TooManyTries => {
            "Too many wrong codes, so that code no longer works. The link still does. For a new \
             code, start pairing again on the other device."
        }
        PairingError::NotReady => {
            "The other device isn't ready to pair. Open its pairing screen, or run there: clippond pair"
        }
        PairingError::Unreachable => {
            "Can't reach the other device. Both must be on the same network, or have Tailscale on. \
             If they are, a firewall on the other device may be blocking Clippond."
        }
        PairingError::WrongDevice => "A different device answered. Nothing was paired.",
        PairingError::ThisDevice => "That link belongs to this device. Use it on the other one.",
        PairingError::NeedsUpdate => "The two devices have different versions. Update both.",
        PairingError::TooManyDevices => "One of the two already has 64 devices. Remove one first.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_long_ago_a_device_answered() {
        let ago = |s: u64| last_answer(Some(1_000_000_000), 1_000_000_000 + s * 1000);
        assert_eq!(ago(1), "It last answered 1 second ago.");
        assert_eq!(ago(59), "It last answered 59 seconds ago.");
        assert_eq!(ago(120), "It last answered 2 minutes ago.");
        assert_eq!(ago(3 * 3600), "It last answered 3 hours ago.");
        assert_eq!(ago(50 * 3600), "It last answered 2 days ago.");
        // A clock that was set back.
        assert_eq!(
            last_answer(Some(5000), 0),
            "It last answered 0 seconds ago."
        );
        assert_eq!(
            last_answer(None, 0),
            "It has not answered since Clippond started."
        );
    }
}
