//! Where a clip came from, and how far it got.

use super::{computer, quoted, sentence};
use clippond_core::api::{ClipKind, Delivery, Device, DeviceState, LastClip, RefusedBecause, View};

/// Which way a clip went that is certain to have arrived.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Direction {
    Outgoing,
    Incoming,
}

pub fn it_works(d: &Device, direction: Direction) -> String {
    let name = quoted(&d.name);
    sentence(match direction {
        Direction::Outgoing => format!("It works. {name} has received a clip."),
        Direction::Incoming => format!("It works. A clip came from {name}."),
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
            ([], 0) => concat!("Copied on this ", computer!()).into(),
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
