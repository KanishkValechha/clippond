//! `clippond remove` and `clippond fetch`, which name a paired device.

use crate::{
    Failure, Outcome,
    connection::{PATIENCE, next_view, tell, until, watch},
    options,
};
use clippond_core::{
    api::{Command, Device, DeviceState, Event, Stage},
    control::{Reply, Request},
    identity::DeviceId,
};
use std::{
    io,
    path::Path,
    time::{Duration, Instant},
};

pub fn remove(dir: &Path, which: &str) -> Outcome {
    let mut watch = watch(dir, &Request::Watch)?;
    let v = next_view(&mut watch, Some(Instant::now() + PATIENCE))?;
    let (id, name) = pick(&v.devices, which)?;
    tell(
        dir,
        Command::RemoveDevice {
            device: id,
            and_introduced: false,
        },
    )?;
    until(&mut watch, |v| {
        v.devices.iter().all(|d| d.id != id).then_some(())
    })?;
    println!("Removed {name}. Your other devices will stop trusting it too.");
    Ok(())
}

/// Asks a device for the clip it had, however old.
pub fn fetch(dir: &Path, which: &str) -> Outcome {
    let mut watch = watch(dir, &Request::Watch)?;
    let v = next_view(&mut watch, Some(Instant::now() + PATIENCE))?;
    let (id, name) = pick(&v.devices, which)?;
    let device = v.devices.iter().find(|d| d.id == id);
    if device.is_some_and(|d| d.state != DeviceState::Connected) {
        return Err(Failure::new(format!("{name} isn't connected.")));
    }
    if device.is_some_and(|d| !d.has_older_clip) {
        return Err(Failure::new(format!(
            "{name} has nothing older that you don't have."
        )));
    }
    tell(dir, Command::GetLastClip { device: id })?;
    let by = Instant::now() + Duration::from_secs(60);
    loop {
        let left = by
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(1));
        match watch.next(Some(left)) {
            Ok(Some(Reply::Event(Event::Trace {
                stage: Stage::Written,
                peer,
                ..
            }))) if peer == Some(id) => {
                println!("Got it from {name}. It is on this device's clipboard.");
                return Ok(());
            }
            Ok(Some(_)) => {}
            Ok(None) => return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()),
            Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                return Err(Failure::new(format!("{name} did not send it.")));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// Finds a device by its name, or by the start of its ID.
fn pick(devices: &[Device], which: &str) -> Outcome<(DeviceId, String)> {
    let named: Vec<_> = devices
        .iter()
        .filter(|d| d.name.to_lowercase() == which.to_lowercase())
        .collect();
    let found = if named.is_empty() && which.len() >= 4 {
        devices
            .iter()
            .filter(|d| d.id.to_text().starts_with(which))
            .collect()
    } else {
        named
    };
    let asked = if options::can_repeat(which) {
        which
    } else {
        "that"
    };
    match found[..] {
        [d] => Ok((d.id, d.name.clone())),
        [] => Err(Failure::new(format!(
            "No paired device is called {asked}. To see them all, run: clippond devices"
        ))),
        _ => Err(Failure::new(format!(
            "More than one device is called {asked}. Use the ID shown by: clippond devices"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_is_found_by_name_or_id() {
        let device = |n: u8, name: &str| Device {
            id: DeviceId([n; 32]),
            name: name.into(),
            platform: String::new(),
            state: DeviceState::Connected,
            reason: None,
            path: None,
            rtt_us: None,
            last_contact_ms: None,
            paused: false,
            has_older_clip: false,
            introduced_by: None,
            introduced: Vec::new(),
            why: None,
            version: None,
        };
        let all = [
            device(1, "Studio"),
            device(2, "Laptop"),
            device(3, "laptop"),
        ];
        let id = |which: &str| pick(&all, which).ok().map(|(id, _)| id);
        assert_eq!(id("studio"), Some(all[0].id));
        assert_eq!(id(&all[1].id.to_text()[..8]), Some(all[1].id));
        // Two answer to this name, and an ID needs a few letters.
        assert_eq!(id("laptop"), None);
        assert_eq!(id(&all[1].id.to_text()[..2]), None);
        assert_eq!(id("phone"), None);
    }
}
