//! Turns what the engine reports into plain words.

use clipsync_clipboard::Access;
use clipsync_core::{
    api::{
        ClipKind, Delivery, Device, DeviceState, LastClip, NotSent, NoticeKind, PairingError,
        PairingOffer, RefusedBecause, View,
    },
    control::Reply,
    identity::DeviceId,
    net::PathClass,
    pairing::PairLink,
};
use std::collections::HashMap;

/// For scripts. A pairing code has no business in their logs.
pub fn json(mut v: View) {
    v.pairing = None;
    print_json(&v);
}

pub fn json_devices(v: &View) {
    print_json(&v.devices);
}

pub fn json_reply(reply: Reply) {
    match reply {
        Reply::View(mut v) => {
            v.pairing = None;
            print_json(&Reply::View(v));
        }
        r => print_json(&r),
    }
}

fn print_json(v: &impl serde::Serialize) {
    println!(
        "{}",
        serde_json::to_string(v).expect("these always fit in JSON")
    );
}

pub fn status(v: &View) {
    let listening = match v.port {
        Some(p) => format!("listening on port {p}"),
        None => "not reachable, because it can't listen for connections".into(),
    };
    println!(
        "{}: {listening}{}",
        v.name,
        if v.paused { ", paused" } else { "" }
    );
    if let Some(why) = clipboard(&v.clipboard) {
        println!("{why}");
    }
    println!();
    devices(v);
    if let Some(l) = &v.last {
        println!();
        println!("Last clip: {}", clip(l, v));
        for (id, d) in &l.deliveries {
            println!("  {}: {}", name_of(v, id), delivery(*d));
        }
    }
    let notices: Vec<_> = v.notices.iter().map(|n| notice(&n.kind)).collect();
    if !notices.is_empty() {
        println!();
        for n in notices {
            println!("{n}");
        }
    }
}

/// None if there is nothing to say.
fn clipboard(a: &Access) -> Option<String> {
    Some(match a {
        Access::Allowed => return None,
        Access::NeedsUser => {
            "Copies made here are not sent, because this computer wants you to allow Clip Sync to \
             read the clipboard first."
                .into()
        }
        Access::Denied => {
            "Copies made here are not sent, because this computer does not let Clip Sync read the \
             clipboard."
                .into()
        }
        Access::Unsupported(why) => format!("The clipboard can't be used here: {why}"),
    })
}

pub fn devices(v: &View) {
    if v.devices.is_empty() {
        println!("No paired devices. To add one, run: clipsync pair");
    }
    for d in &v.devices {
        println!("{}  {}  ID {}", d.name, state(d), &d.id.to_text()[..8]);
        if let Some(why) = d
            .reason
            .as_ref()
            .filter(|_| d.state != DeviceState::Connected)
        {
            println!("  {why}");
        }
        if d.state != DeviceState::Connected {
            println!("  {}", last_answer(d.last_contact_ms, now_ms()));
        }
        if d.has_older_clip {
            println!("  It has a clip too old to come over by itself. For it, run: clipsync fetch");
        }
    }
}

fn now_ms() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |d| d.as_millis() as u64)
}

fn last_answer(at_ms: Option<u64>, now_ms: u64) -> String {
    let Some(at) = at_ms else {
        return "It has not answered since Clip Sync started.".into();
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

fn state(d: &Device) -> String {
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

fn name_of(v: &View, id: &DeviceId) -> String {
    let known = v.devices.iter().find(|d| d.id == *id);
    known.map_or_else(|| "a device no longer paired".into(), |d| d.name.clone())
}

fn clip(l: &LastClip, v: &View) -> String {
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

fn delivery(d: Delivery) -> String {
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

fn notice(n: &NoticeKind) -> String {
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
        PairingError::BadLink => "That is not a Clip Sync link.",
        PairingError::Expired => "That link or code is too old. Get a new one.",
        PairingError::WrongCode => "Wrong code.",
        PairingError::TooManyTries => {
            "Too many wrong codes, so that code no longer works. The link still does. For a new \
             code, start pairing again on the other device."
        }
        PairingError::NotReady => {
            "The other device isn't ready to pair. Open its pairing screen, or run there: clipsync pair"
        }
        PairingError::Unreachable => {
            "Can't reach the other device. Both must be on the same network, or have Tailscale on."
        }
        PairingError::WrongDevice => "A different device answered. Nothing was paired.",
        PairingError::ThisDevice => "That link belongs to this device. Use it on the other one.",
        PairingError::NeedsUpdate => "The two devices have different versions. Update both.",
        PairingError::TooManyDevices => "One of the two already has 64 devices. Remove one first.",
    }
}

/// Shows the link and the code, or what has become of them.
pub fn offer(offer: &PairingOffer, before: Option<&PairingOffer>) {
    if before.is_some_and(|b| b.link == offer.link) && offer.code.is_none() {
        println!();
        println!("{SPENT}");
        return;
    }
    if before.is_some() {
        println!();
        println!("The old link and code no longer work. Here are new ones:");
    }
    println!("On the other device, use this link:");
    println!("{}", offer.link);
    match &offer.code {
        Some(code) => {
            println!("Or this code: {code}");
            let addrs = offer
                .link
                .parse::<PairLink>()
                .map(|l| l.addrs)
                .unwrap_or_default();
            if let Some(a) = addrs.first() {
                println!("  with: clipsync join {}", a.addr);
            }
        }
        None => println!("{SPENT}"),
    }
    println!("Waiting. Press Ctrl+C to give up.");
}

const SPENT: &str = "The code was entered wrongly three times, so it no longer works. The link \
                     above still does. For a new code, press Ctrl+C and run: clipsync pair";

/// Prints each piece of news once.
#[derive(Default)]
pub struct Changes {
    clipboard: Option<String>,
    states: HashMap<DeviceId, String>,
    clip: String,
    deliveries: HashMap<DeviceId, String>,
    last_notice: u64,
}

impl Changes {
    pub fn print(&mut self, reply: Reply) {
        let Reply::View(v) = reply else { return };
        let access = clipboard(&v.clipboard);
        if access != self.clipboard {
            println!(
                "{}",
                access
                    .as_deref()
                    .unwrap_or("The clipboard can be read again.")
            );
            self.clipboard = access;
        }
        for d in &v.devices {
            // The round trip changes all the time and is no news.
            let s = state(&Device {
                rtt_us: None,
                ..d.clone()
            });
            if self
                .states
                .insert(d.id, s.clone())
                .is_none_or(|old| old != s)
            {
                println!("{}: {s}", d.name);
            }
        }
        self.states
            .retain(|id, _| v.devices.iter().any(|d| d.id == *id));
        if let Some(l) = &v.last {
            let key = format!("{:?}{}", l.id, l.at_ms);
            if self.clip != key {
                self.clip = key;
                self.deliveries.clear();
                println!("New clip: {}", clip(l, &v));
            }
            for (id, d) in &l.deliveries {
                let s = match d {
                    Delivery::Sending { .. } => "sending".into(),
                    d => delivery(*d),
                };
                if self
                    .deliveries
                    .insert(*id, s.clone())
                    .is_none_or(|old| old != s)
                {
                    println!("  {}: {s}", name_of(&v, id));
                }
            }
        }
        for n in v.notices.iter().filter(|n| n.id > self.last_notice) {
            println!("{}", notice(&n.kind));
        }
        self.last_notice = v
            .notices
            .iter()
            .map(|n| n.id)
            .fold(self.last_notice, u64::max);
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
            "It has not answered since Clip Sync started."
        );
    }
}
