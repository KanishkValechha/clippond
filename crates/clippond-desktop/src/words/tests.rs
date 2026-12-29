use super::{devices::ago, *};
use clippond_clipboard::Access;
use clippond_core::{
    api::{
        self, ClipKind, Delivery, Device, DeviceState, LastClip, Notice, NoticeKind, PairingError,
        RefusedBecause, Unreachable, View,
    },
    identity::DeviceId,
    net::PathClass,
};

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
        version: Some("0.1.2".into()),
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
    assert_eq!(plain(&icon(&v, None)), "Connected to Phone");
    let said = plain(&icon(&v, Some("0.1.2")));
    assert_eq!(said, "Connected to Phone. Clippond 0.1.2 is out.");
    for access in [Access::Denied, Access::NeedsUser] {
        v.clipboard = access;
        let said = plain(&icon(&v, None));
        assert!(
            said.starts_with("Connected to Phone. macOS doesn't let"),
            "{said}"
        );
    }
    (v.clipboard, v.port) = (Access::Unsupported("why".into()), None);
    assert_eq!(Problem::all(&v), [Problem::NoPort, Problem::NoClipboard]);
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
            "Clippond isn't running there",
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
            concat!("No longer trusts this ", computer!()),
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
        (&[], concat!("Copied on this ", computer!())),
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
            id: clippond_clipboard::ClipId([0; 16]),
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
        id: clippond_clipboard::ClipId([0; 16]),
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
        it_works(&v.devices[0], Direction::Outgoing),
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
        (BadLink, "not a Clippond link"),
        (Expired, "has expired"),
        (WrongCode, "code is wrong"),
        (TooManyTries, "Too many wrong codes"),
        (NotReady, "Open the pairing screen"),
        (Unreachable, "a firewall on that device may be blocking"),
        (WrongDevice, "Another device answered"),
        (ThisDevice, concat!("belongs to this ", computer!())),
        (NeedsUpdate, "Update Clippond"),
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
