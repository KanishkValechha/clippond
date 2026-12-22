//! What the app says. Short, plain, and never more hopeful than the truth.

use clipsync_clipboard::Access;
use clipsync_core::{
    api::{
        ClipKind, Delivery, Device, DeviceState, LastClip, NotSent, Notice, NoticeKind,
        PairingError, RefusedBecause, Unreachable, View,
    },
    net::PathClass,
};

/// A name inside a sentence. The marks around it keep one that is written from
/// right to left from turning the rest of the sentence around.
pub fn quoted(name: &str) -> String {
    format!("\u{2068}{name}\u{2069}")
}

/// A sentence with names in it reads from left to right, whatever it begins with.
pub fn sentence(text: String) -> String {
    match text.contains('\u{2068}') {
        true => format!("\u{200e}{text}"),
        false => text,
    }
}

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
pub fn ago(then_ms: u64, now_ms: u64) -> String {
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
            Unreachable::NotRunning => "Clip Sync isn't running there",
            Unreachable::Closed => "Closed on that device",
            Unreachable::WrongDevice => "Another device has its address",
            Unreachable::Version => "One of the two needs an update",
            Unreachable::NotTrusted => "No longer trusts this Mac",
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
            Unreachable::NotFound => "Open Clip Sync there, on the same network.".into(),
            Unreachable::NotRunning | Unreachable::Closed => "Open it there to go on.".into(),
            Unreachable::WrongDevice => {
                "It is found again once both are on the same network.".into()
            }
            Unreachable::Version => "Update Clip Sync on both devices.".into(),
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
        None => "Paired on this Mac".into(),
        Some(by) => match all.iter().find(|o| o.id == by) {
            Some(by) => sentence(format!("Added by {}", quoted(&by.name))),
            None => "Added by another device".into(),
        },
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

/// What keeps things from working and has to do with this Mac.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trouble {
    NoPort,
    NetworkRefused,
    NoAccess,
    NoClipboard,
}

impl Trouble {
    pub fn all(v: &View) -> Vec<Trouble> {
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
            Self::NoPort => "Other devices can't reach this Mac. Quit Clip Sync and open it again.",
            Self::NetworkRefused => {
                // Nobody can tell whether it has asked already.
                "Clip Sync can't use your local network. If macOS asks, allow it. Otherwise \
                 turn it on under Privacy & Security, Local Network."
            }
            Self::NoAccess => {
                "macOS doesn't let Clip Sync read what you copy. Set it to “Always Allow” \
                 in System Settings."
            }
            Self::NoClipboard => "The clipboard can't be read right now. Still trying.",
        }
    }
}

/// "Tablet, Server and 3 more"
pub fn names(all: &[&str]) -> String {
    let all: Vec<_> = all.iter().map(|n| quoted(n)).collect();
    sentence(match all.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
    })
}

/// Which way a clip went that is certain to have arrived.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    There,
    Here,
}

pub fn it_works(d: &Device, way: Way) -> String {
    let name = quoted(&d.name);
    sentence(match way {
        Way::There => format!("It works. {name} has received a clip."),
        Way::Here => format!("It works. A clip came from {name}."),
    })
}

/// What stands between a new device and its first clip, if anything does.
/// `not_taken` when one came from there and the clipboard here refused it.
pub fn first_clip(d: &Device, v: &View, not_taken: bool) -> String {
    let name = quoted(&d.name);
    if not_taken {
        return sentence(format!(
            "A clip came from {name}, but the clipboard here didn't take it. Copy it again."
        ));
    }
    let delivery = v.last.as_ref().filter(|c| c.from.is_none());
    let delivery = delivery.and_then(|c| c.deliveries.iter().find(|(id, _)| *id == d.id));
    sentence(match (d.state, delivery) {
        _ if d.paused => format!("{name} is paused. Resume it there first."),
        (
            DeviceState::Connected | DeviceState::Checking,
            Some((_, Delivery::Refused { reason })),
        ) => {
            format!("{name} {}. Copy something else.", refused(*reason))
        }
        (DeviceState::Connected | DeviceState::Checking, _) => {
            "Copy something on either device.".into()
        }
        _ => format!("Waiting for {name} to connect."),
    })
}

fn refused(reason: RefusedBecause) -> &'static str {
    match reason {
        RefusedBecause::Newer => "has something newer",
        RefusedBecause::Paused => "is paused",
        RefusedBecause::TooLarge => "can't take anything that large",
        RefusedBecause::TooOld => "came back too late for it",
        RefusedBecause::Failed => "could not take it",
    }
}

/// What the menu bar icon says for itself. Someone who never opens the popup
/// should hear of trouble as well.
pub fn icon(v: &View) -> String {
    let mut all = summary(v);
    for trouble in Trouble::all(v) {
        if !all.ends_with('.') {
            all.push('.');
        }
        all.push(' ');
        all.push_str(trouble.words());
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

pub fn pairing_error(e: PairingError) -> &'static str {
    match e {
        PairingError::BadLink => "That is not a Clip Sync link.",
        PairingError::Expired => "That link or code has expired. Use the one shown now.",
        PairingError::WrongCode => "That code is wrong. Check the other screen and try again.",
        PairingError::TooManyTries => {
            "Too many wrong codes. Show a new code on the other device, then enter that one."
        }
        PairingError::NotReady => "Open the pairing screen on the other device, then try again.",
        PairingError::Unreachable => {
            "Can't reach that device. Check that both are on the same network, then try again."
        }
        PairingError::WrongDevice => "Another device answered. Scan or copy the link again.",
        PairingError::ThisDevice => "That link belongs to this Mac.",
        PairingError::NeedsUpdate => "Update Clip Sync on both devices, then try again.",
        PairingError::TooManyDevices => {
            "One of the two has no room for another device. Remove one there first."
        }
    }
}

pub fn clip_kind(c: &LastClip) -> String {
    let what = match c.kind {
        ClipKind::Text => "Text",
        ClipKind::Link => "Link",
        ClipKind::Image => "Image",
    };
    match c.dimensions {
        Some((w, h)) => format!("{what}, {w} × {h}"),
        None => what.into(),
    }
}

/// Where the last clip came from, or how far it got. Who has it leads. The
/// percentage is only for the eye, as a screen reader would read out each one.
pub fn clip_status(c: &LastClip, v: &View, percent: bool) -> String {
    let device = |id| v.devices.iter().find(|d| d.id == id);
    if let Some(from) = c.from {
        return sentence(match device(from) {
            Some(d) => format!("From {}", quoted(&d.name)),
            None => "From a removed device".into(),
        });
    }
    let (mut got, mut waiting) = (Vec::new(), Vec::new());
    let (mut busy, mut trouble) = (None, None);
    let there = c.deliveries.iter();
    let there: Vec<_> = there
        .filter_map(|(id, d)| Some((device(*id)?, d)))
        .collect();
    for (device, delivery) in &there {
        let name = quoted(&device.name);
        let online = matches!(device.state, DeviceState::Connected | DeviceState::Checking);
        match delivery {
            Delivery::OnClipboard => got.push(name),
            Delivery::Waiting => waiting.push(name),
            // It left before it could say whether its clipboard took it.
            Delivery::Received if !online => waiting.push(name),
            Delivery::Sending { sent, total } if percent => {
                let done = (sent * 100).checked_div(*total).unwrap_or(0);
                busy.get_or_insert(format!("Sending to {name}, {done}%"));
            }
            // The content is there, and is about to be put on the clipboard. That takes
            // milliseconds, so it is no news of its own.
            Delivery::Sending { .. } | Delivery::Received => {
                busy.get_or_insert(format!("Sending to {name}"));
            }
            Delivery::Retrying => _ = busy.get_or_insert(format!("Trying {name} again")),
            // One that isn't there was too late for it, and that is no failure.
            Delivery::Refused { reason } if online => {
                trouble.get_or_insert(format!("{name} {}", refused(*reason)));
            }
            Delivery::Refused { .. } => {}
        }
    }
    let nobody = got.is_empty() && busy.is_none() && trouble.is_none();
    if nobody {
        return sentence(match (waiting.as_slice(), there.len()) {
            ([one], _) => format!("Not received yet, waiting for {one}"),
            ([], 0) => "Copied on this Mac".into(),
            ([], _) => "Not received by any device".into(),
            (more, _) => format!("Not received yet, waiting for {} devices", more.len()),
        });
    }
    let received = match got.as_slice() {
        [] => None,
        [one] => Some(format!("Received by {one}")),
        more => Some(format!("Received by {} devices", more.len())),
    };
    let waiting = (!waiting.is_empty()).then(|| format!("{} waiting", waiting.len()));
    let parts = [received, busy, trouble, waiting].into_iter().flatten();
    sentence(parts.collect::<Vec<_>>().join(" · "))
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
            format!("{} removed this Mac. Pair again to go on.", quoted(name))
        }
        NoticeKind::NotSaved => {
            "Can't save to the disk. Make some room, or a restart loses the latest changes.".into()
        }
        NoticeKind::NotSent { why } => match why {
            NotSent::TooLarge => "Not sent: it is over 50 MB.",
            NotSent::Files => "Not sent: files stay on this Mac for now.",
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

/// "482 913", because people read a code in halves.
pub fn grouped(code: &str) -> String {
    match code.split_at_checked(3) {
        Some((a, b)) if !b.is_empty() => format!("{a} {b}"),
        _ => code.into(),
    }
}

/// "4 8 2, 9 1 3". Otherwise a screen reader says "four hundred and eighty-two
/// thousand".
pub fn spelled(code: &str) -> String {
    let digits = |s: &str| s.chars().map(String::from).collect::<Vec<_>>().join(" ");
    match code.split_at_checked(3) {
        Some((a, b)) if !b.is_empty() => format!("{}, {}", digits(a), digits(b)),
        _ => digits(code),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clipsync_core::{api, identity::DeviceId};

    #[test]
    fn time() {
        let at = |s: u64| ago(1_000_000, 1_000_000 + s * 1000);
        assert_eq!(at(59), "just now");
        assert_eq!(at(60), "1 minute ago");
        assert_eq!(at(7300), "2 hours ago");
        assert_eq!(at(86_400 * 3), "3 days ago");
        // The clock was set back.
        assert_eq!(ago(5000, 1000), "just now");
    }

    /// Without the marks around names.
    fn plain(text: &str) -> String {
        text.replace(['\u{200e}', '\u{2068}', '\u{2069}'], "")
    }

    const NOW: u64 = 1_798_200_000_000;

    fn device(n: u8, name: &str, state: DeviceState, why: Option<Unreachable>) -> Device {
        Device {
            id: DeviceId([n; 32]),
            name: name.into(),
            platform: "Linux".into(),
            state,
            reason: api::reason(state, why, name),
            why,
            path: None,
            rtt_us: None,
            last_contact_ms: Some(NOW - 3 * 3_600_000),
            paused: false,
            has_older_clip: false,
            introduced_by: None,
            introduced: vec![],
        }
    }

    fn view(devices: Vec<Device>) -> View {
        View {
            me: DeviceId([0; 32]),
            name: "Mac".into(),
            paused: false,
            clipboard: Access::Allowed,
            port: Some(1),
            network_refused: false,
            devices,
            last: None,
            pairing: None,
            attempt: None,
            nearby: vec![],
            notices: vec![],
        }
    }

    const STATES: [(DeviceState, &str); 5] = [
        (DeviceState::Connected, "Connected"),
        (DeviceState::Checking, "Checking"),
        (DeviceState::Reconnecting, "Reconnecting"),
        (DeviceState::Asleep, "Asleep"),
        (DeviceState::NotReachable, "Not reachable"),
    ];

    #[test]
    fn states() {
        for (s, words) in STATES {
            assert_eq!(state(s), words);
        }
    }

    #[test]
    fn the_summary_counts_only_what_is_connected() {
        use DeviceState::*;
        let of = |states: &[DeviceState]| {
            let devices = states.iter().enumerate();
            let devices = devices.map(|(i, s)| device(i as u8 + 1, ["A", "B", "C"][i], *s, None));
            plain(&summary(&view(devices.collect())))
        };
        assert_eq!(of(&[]), "No devices yet");
        assert_eq!(of(&[Connected]), "Connected to A");
        for s in [Checking, Reconnecting, Asleep, NotReachable] {
            assert_eq!(of(&[s]), "A is not connected", "{s:?}");
            assert_eq!(of(&[s, Asleep]), "No device is connected", "{s:?}");
            assert_eq!(of(&[s, Connected]), "Connected to B", "{s:?}");
            assert_eq!(of(&[Connected, s, Connected]), "Connected to 2 devices");
        }
        let mut paused = view(vec![device(1, "A", Connected, None)]);
        paused.paused = true;
        assert_eq!(summary(&paused), "Paused. Nothing is sent or received.");
    }

    #[test]
    fn the_icon_tells_of_trouble() {
        let mut v = view(vec![device(1, "Phone", DeviceState::Connected, None)]);
        assert_eq!(plain(&icon(&v)), "Connected to Phone");
        for access in [Access::Denied, Access::NeedsUser] {
            v.clipboard = access;
            let said = plain(&icon(&v));
            assert!(
                said.starts_with("Connected to Phone. macOS doesn't let"),
                "{said}"
            );
        }
        (v.clipboard, v.port) = (Access::Unsupported("why".into()), None);
        assert_eq!(Trouble::all(&v), [Trouble::NoPort, Trouble::NoClipboard]);
    }

    #[test]
    fn a_line_repeats_neither_name_nor_state() {
        use DeviceState::*;
        let at = |state, why| device(1, "MacBook Air", state, why);
        for (d, line) in [
            (at(Asleep, None), "Last answered 3 hours ago"),
            (at(Reconnecting, None), "Last answered 3 hours ago"),
            (
                at(NotReachable, Some(Unreachable::NoAnswer)),
                "Last answered 3 hours ago",
            ),
            (
                at(NotReachable, Some(Unreachable::Closed)),
                "Closed on that device",
            ),
            (
                at(NotReachable, Some(Unreachable::NotFound)),
                "Not found on this network yet",
            ),
            (
                at(NotReachable, Some(Unreachable::NotRunning)),
                "Clip Sync isn't running there",
            ),
            (
                at(NotReachable, Some(Unreachable::WrongDevice)),
                "Another device has its address",
            ),
            (
                at(NotReachable, Some(Unreachable::Version)),
                "One of the two needs an update",
            ),
            (
                at(NotReachable, Some(Unreachable::NotTrusted)),
                "No longer trusts this Mac",
            ),
        ] {
            assert_eq!(device_line(&d, NOW), line);
            // What fits into one line of the popup.
            assert!(line.len() <= 32 && !line.contains(&d.name), "{line}");
            let more = device_detail(&d, &[], NOW);
            // The row says why, so this says what to do.
            assert_eq!(!more[0].ends_with('.'), d.state != NotReachable, "{more:?}");
            assert!(
                more.iter().all(|m| !m.contains("isn't running")),
                "{more:?}"
            );
            assert!(!more.contains(&line.to_string()), "{more:?}");
        }
        let mut on = at(Connected, None);
        (on.path, on.paused) = (Some(PathClass::Vpn), true);
        assert_eq!(device_line(&on, NOW), "Linux · VPN · paused there");
        let new = Device {
            last_contact_ms: None,
            ..at(Reconnecting, None)
        };
        assert_eq!(device_line(&new, NOW), "Not connected yet");
    }

    #[test]
    fn a_clip_leads_with_who_has_it() {
        use Delivery::*;
        use DeviceState::*;
        let refused = |reason| Refused { reason };
        let late = refused(RefusedBecause::TooOld);
        // Who there is, what became of the clip there, and what is said.
        type Case<'a> = (&'a [(DeviceState, Delivery)], &'a str);
        let cases: [Case; 22] = [
            (&[], "Copied on this Mac"),
            (&[(Connected, OnClipboard)], "Received by A"),
            // There, but not on its clipboard yet, and it may never be.
            (&[(Connected, Received)], "Sending to A"),
            (
                &[(Connected, Received), (Connected, OnClipboard)],
                "Received by B · Sending to A",
            ),
            (
                &[(Asleep, Waiting), (Connected, OnClipboard)],
                "Received by B · 1 waiting",
            ),
            (
                &[
                    (Asleep, Waiting),
                    (NotReachable, Waiting),
                    (Connected, OnClipboard),
                ],
                "Received by C · 2 waiting",
            ),
            // It got the clip and left.
            (
                &[(Asleep, OnClipboard), (NotReachable, late)],
                "Received by A",
            ),
            (
                &[(Asleep, Received), (NotReachable, late)],
                "Not received yet, waiting for A",
            ),
            (
                &[(NotReachable, late), (Connected, OnClipboard)],
                "Received by B",
            ),
            (
                &[
                    (Connected, OnClipboard),
                    (Connected, OnClipboard),
                    (Asleep, late),
                ],
                "Received by 2 devices",
            ),
            (&[(Asleep, Waiting)], "Not received yet, waiting for A"),
            (
                &[(Asleep, Waiting), (Asleep, late)],
                "Not received yet, waiting for A",
            ),
            (
                &[(Asleep, Waiting), (Asleep, Waiting)],
                "Not received yet, waiting for 2 devices",
            ),
            (&[(Asleep, late)], "Not received by any device"),
            (
                &[(Asleep, late), (NotReachable, late)],
                "Not received by any device",
            ),
            (
                &[(Connected, Sending { sent: 1, total: 4 })],
                "Sending to A, 25%",
            ),
            (
                &[
                    (Connected, OnClipboard),
                    (Connected, Sending { sent: 0, total: 0 }),
                ],
                "Received by A · Sending to B, 0%",
            ),
            (
                &[(Checking, Retrying), (Connected, OnClipboard)],
                "Received by B · Trying A again",
            ),
            (
                &[
                    (Connected, refused(RefusedBecause::Failed)),
                    (Connected, OnClipboard),
                ],
                "Received by B · A could not take it",
            ),
            (
                &[(Connected, refused(RefusedBecause::TooLarge))],
                "A can't take anything that large",
            ),
            (
                &[(Connected, refused(RefusedBecause::Paused))],
                "A is paused",
            ),
            (
                &[(Connected, refused(RefusedBecause::Newer))],
                "A has something newer",
            ),
        ];
        for (there, words) in cases {
            let ids = (1..).map(|n| DeviceId([n; 32]));
            let clip = LastClip {
                id: clipsync_clipboard::ClipId([0; 16]),
                kind: ClipKind::Text,
                size: 1,
                dimensions: None,
                from: None,
                at_ms: 0,
                deliveries: ids.zip(there.iter().map(|(_, d)| *d)).collect(),
                preview: None,
            };
            let devices = there.iter().zip(1..).zip(["A", "B", "C"]);
            let v = view(
                devices
                    .map(|(((s, _), n), name)| device(n, name, *s, None))
                    .collect(),
            );
            assert_eq!(plain(&clip_status(&clip, &v, true)), words, "{there:?}");
            assert!(!clip_status(&clip, &v, false).contains('%'));
        }
        let mut from = view(vec![device(1, "Phone", Asleep, None)]);
        let clip = |n| LastClip {
            id: clipsync_clipboard::ClipId([0; 16]),
            kind: ClipKind::Image,
            size: 1,
            dimensions: Some((800, 600)),
            from: Some(DeviceId([n; 32])),
            at_ms: 0,
            deliveries: vec![],
            preview: None,
        };
        assert_eq!(plain(&clip_status(&clip(1), &from, true)), "From Phone");
        from.devices.clear();
        assert_eq!(clip_status(&clip(1), &from, true), "From a removed device");
        assert_eq!(clip_kind(&clip(1)), "Image, 800 × 600");
    }

    /// Hebrew here, as an example of what is written from right to left.
    #[test]
    fn a_name_cannot_turn_a_sentence_around() {
        let name = "\u{5d0}\u{5d1}\u{5d2}";
        let marked = format!("\u{2068}{name}\u{2069}");
        let v = view(vec![device(1, name, DeviceState::Connected, None)]);
        let notice = |kind| {
            super::notice(&Notice {
                id: 1,
                at_ms: 0,
                kind,
                others: 0,
            })
        };
        for text in [
            summary(&v),
            first_clip(&device(1, name, DeviceState::Asleep, None), &v, false),
            it_works(&v.devices[0], Way::There),
            names(&[name, "B"]),
            notice(NoticeKind::RemovedByOther { name: name.into() }),
            notice(NoticeKind::DeviceAdded {
                device: DeviceId([2; 32]),
                name: "B".into(),
                by: Some(name.into()),
                by_id: None,
            }),
        ] {
            assert!(
                text.starts_with('\u{200e}') && text.contains(&marked),
                "{text:?}"
            );
            // Never without them.
            assert_eq!(text.matches(name).count(), text.matches(&marked).count());
        }
        assert_eq!(sentence("Paused.".into()), "Paused.");
    }

    #[test]
    fn every_pairing_error_has_words_of_its_own() {
        use PairingError::*;
        for (e, part) in [
            (BadLink, "not a Clip Sync link"),
            (Expired, "has expired"),
            (WrongCode, "code is wrong"),
            (TooManyTries, "Too many wrong codes"),
            (NotReady, "Open the pairing screen"),
            (Unreachable, "Can't reach that device"),
            (WrongDevice, "Another device answered"),
            (ThisDevice, "belongs to this Mac"),
            (NeedsUpdate, "Update Clip Sync"),
            (TooManyDevices, "no room"),
        ] {
            assert!(
                pairing_error(e).contains(part),
                "{e:?}: {}",
                pairing_error(e)
            );
        }
    }

    #[test]
    fn codes() {
        assert_eq!(grouped("482913"), "482 913");
        assert_eq!(spelled("482913"), "4 8 2, 9 1 3");
        assert_eq!(grouped(""), "");
    }
}
