//! What the engine may tell the popup.

use super::*;

pub(super) const LINK: &str = "clippond://pair?v=1&k=3q2-7wABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhs&\
    s=AAECAwQFBgcICQoLDA0ODw&a=192.168.1.24:48653,vpn:100.64.1.2:48653&e=1798200000";

/// When all of this happens, in milliseconds since 1970.
pub(super) const NOW: u64 = 1_798_200_000_000;

pub(super) fn first_run() -> View {
    View {
        me: DeviceId([1; 32]),
        name: "Studio".into(),
        paused: false,
        clipboard: Access::Allowed,
        port: Some(48653),
        network_refused: false,
        devices: vec![],
        last: None,
        pairing: None,
        attempt: None,
        nearby: vec![],
        notices: vec![],
    }
}

pub(super) fn offering() -> View {
    let pairing = PairingOffer {
        link: LINK.into(),
        code: Some("482913".into()),
        expires_at_ms: NOW + 120_000,
    };
    View {
        pairing: Some(pairing),
        ..first_run()
    }
}

pub(super) fn near(n: usize, name: &str, platform: &str) -> Nearby {
    Nearby {
        key: format!("{n}"),
        name: name.into(),
        platform: platform.into(),
    }
}

/// With what the engine gives for this state, and nothing it wouldn't.
pub(super) fn device(n: u8, name: &str, platform: &str, state: DeviceState) -> Device {
    let why = (state == DeviceState::NotReachable).then_some(Unreachable::NoAnswer);
    let linked = matches!(state, DeviceState::Connected | DeviceState::Checking);
    Device {
        id: DeviceId([n; 32]),
        name: name.into(),
        platform: platform.into(),
        state,
        reason: api::reason(state, why, name),
        why,
        path: linked.then_some(PathClass::Lan),
        rtt_us: linked.then_some(2400),
        last_contact_ms: Some(NOW - 7 * 60_000),
        paused: false,
        has_older_clip: false,
        introduced_by: None,
        introduced: vec![],
        version: Some("0.1.2".into()),
    }
}

pub(super) fn unreachable(n: u8, name: &str, why: Unreachable) -> Device {
    let state = DeviceState::NotReachable;
    Device {
        reason: api::reason(state, Some(why), name),
        why: Some(why),
        ..device(n, name, "Linux", state)
    }
}

/// Every paired device has its place in the deliveries, also one that is away.
pub(super) fn copied(deliveries: Vec<(u8, Delivery)>) -> Option<LastClip> {
    let deliveries = deliveries.into_iter();
    Some(LastClip {
        id: ClipId([7; 16]),
        kind: ClipKind::Text,
        size: 42,
        dimensions: None,
        from: None,
        at_ms: NOW,
        deliveries: deliveries.map(|(n, d)| (DeviceId([n; 32]), d)).collect(),
        preview: Some("Meet at the north entrance at 18:30".into()),
    })
}

pub(super) fn connected() -> View {
    let mut phone = device(2, "Phone", "Android", DeviceState::Connected);
    phone.introduced = vec![DeviceId([4; 32])];
    let mut asleep = device(4, "MacBook Air", "macOS", DeviceState::Asleep);
    asleep.last_contact_ms = Some(NOW - 3 * 3_600_000);
    asleep.introduced_by = Some(DeviceId([2; 32]));
    View {
        devices: vec![
            phone,
            device(3, "Workshop", "Linux", DeviceState::Reconnecting),
            asleep,
        ],
        last: copied(vec![
            (2, Delivery::OnClipboard),
            (3, Delivery::Waiting),
            (4, Delivery::Waiting),
        ]),
        ..first_run()
    }
}

/// All five, and every way in which one can't be reached.
pub(super) fn all_states() -> View {
    let mut paused = device(3, "Tablet", "Android", DeviceState::Connected);
    (paused.paused, paused.path) = (true, Some(PathClass::Vpn));
    View {
        devices: vec![
            device(2, "Phone", "Android", DeviceState::Connected),
            paused,
            device(4, "Studio display", "macOS", DeviceState::Checking),
            device(5, "Workshop", "Linux", DeviceState::Reconnecting),
            device(6, "MacBook Air", "macOS", DeviceState::Asleep),
            unreachable(7, "Server", Unreachable::NoAnswer),
            unreachable(8, "Kitchen", Unreachable::NotRunning),
            unreachable(9, "Office", Unreachable::Closed),
            unreachable(10, "Old laptop", Unreachable::NotTrusted),
        ],
        last: copied(
            [(2, Delivery::OnClipboard)]
                .into_iter()
                .chain([(
                    3,
                    Delivery::Refused {
                        reason: RefusedBecause::Paused,
                    },
                )])
                .chain([(4, Delivery::Sending { sent: 3, total: 10 })])
                .chain((5..11).map(|n| {
                    (
                        n,
                        Delivery::Refused {
                            reason: RefusedBecause::TooOld,
                        },
                    )
                }))
                .collect(),
        ),
        ..first_run()
    }
}

pub(super) fn not_saved(id: u64) -> Notice {
    Notice {
        id,
        at_ms: 0,
        kind: NoticeKind::NotSaved,
        others: 0,
    }
}
