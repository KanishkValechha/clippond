//! `clippond pair` and `clippond join`.

use crate::{
    Failure, Outcome,
    connection::{PATIENCE, connect, next_view, tell, until, watch},
    options, show,
};
use clippond_core::{
    api::{Command, PairingAttempt, PairingError, View},
    control::Request,
    identity::DeviceId,
    pairing::PairLink,
};
use std::{
    io::{self, BufRead, IsTerminal, Write},
    path::Path,
    time::{Duration, Instant},
};

/// Shows the link and the code until a device has used one of them.
pub fn pair(dir: &Path) -> Outcome {
    let mut watch = watch(dir, &Request::Pair)?;
    let first = next_view(&mut watch, Some(Instant::now() + PATIENCE))?;
    // A device can be paired again, so go by the notice and not by the list.
    let newest = |v: &View| v.notices.iter().map(|n| n.id).max().unwrap_or(0);
    let seen = newest(&first);
    let known = ids(&first);
    let mut shown = None;
    let mut view = first;
    loop {
        use clippond_core::api::NoticeKind::DeviceAdded;
        let added = view
            .notices
            .iter()
            .filter(|n| n.id > seen)
            .find_map(|n| match &n.kind {
                DeviceAdded { name, by: None, .. } => Some(name),
                _ => None,
            });
        if let Some(name) = added.or(paired_since(&known, None, &view)) {
            println!("Paired with {name}.");
            return Ok(());
        }
        match &view.pairing {
            Some(offer) if view.pairing != shown => show::offer(offer, shown.as_ref()),
            None if shown.is_some() => {
                return Err(Failure::new(
                    "Pairing was closed before another device joined.",
                ));
            }
            _ => {}
        }
        shown = view.pairing.clone();
        view = next_view(&mut watch, None)?;
    }
}

/// The app takes its news away as soon as its own window says the same, perhaps
/// before we have seen it. The device stays in the list. A link says which one to
/// wait for, and someone may be pairing another at the same time.
fn paired_since<'a>(
    known: &[DeviceId],
    wanted: Option<DeviceId>,
    view: &'a View,
) -> Option<&'a String> {
    let mut by_hand = view.devices.iter().filter(|d| d.introduced_by.is_none());
    let new = by_hand.find(|d| !known.contains(&d.id) && wanted.is_none_or(|w| w == d.id))?;
    Some(&new.name)
}

fn ids(view: &View) -> Vec<DeviceId> {
    view.devices.iter().map(|d| d.id).collect()
}

/// Uses the link or the code of another device. Asks for what isn't given.
pub fn join(dir: &Path, target: Option<String>, code: Option<String>) -> Outcome {
    // Before asking the user to type anything.
    drop(connect(dir)?);
    let target = match target {
        Some(t) => t,
        None => ask("Link or address from the other device: ")?,
    };
    let (command, wanted) = if target.contains("://") {
        by_link(target, code)?
    } else {
        (by_code(&target, code)?, None)
    };

    // The view may still show how an earlier attempt went.
    let mut watch = watch(dir, &Request::Watch)?;
    tell(dir, Command::CancelPairing)?;
    let known = until(&mut watch, |v| v.attempt.is_none().then(|| ids(v)))?;
    tell(dir, command)?;
    loop {
        // The app has time limits of its own for each step.
        let v = next_view(&mut watch, Some(Instant::now() + Duration::from_secs(30)))?;
        let paired = match &v.attempt {
            Some(PairingAttempt::Paired { name, .. }) => Some(name),
            Some(PairingAttempt::Failed { why }) => {
                return Err(Failure::new(show::pairing_error(*why)));
            }
            Some(PairingAttempt::Connecting) => None,
            None => paired_since(&known, wanted, &v),
        };
        if let Some(name) = paired {
            println!("Paired with {name}.");
            return Ok(());
        }
    }
}

/// Also says which device the link is from.
fn by_link(link: String, code: Option<String>) -> Outcome<(Command, Option<DeviceId>)> {
    if code.is_some() {
        return Err(Failure::usage("A link needs no code."));
    }
    let Ok(PairLink { key, .. }) = link.parse() else {
        return Err(Failure::new(show::pairing_error(PairingError::BadLink)));
    };
    Ok((Command::PairWithLink { link }, Some(key)))
}

fn by_code(address: &str, code: Option<String>) -> Outcome<Command> {
    let target = with_port(address).ok_or_else(|| {
        Failure::usage("That is not a link, or an address like 192.168.1.4 or 192.168.1.4:48653.")
    })?;
    let code = match code {
        Some(c) => c,
        None => ask("Code from the other device: ")?,
    };
    let code: String = code
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Failure::usage("The code is six digits."));
    }
    Ok(Command::PairWithCode { target, code })
}

/// Reads one line, with a prompt if a person is there to see it.
fn ask(prompt: &str) -> Outcome<String> {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        eprint!("{prompt}");
        io::stderr().flush()?;
    }
    let mut line = String::new();
    stdin.lock().read_line(&mut line)?;
    match line.trim() {
        "" => Err(Failure::usage("Nothing was entered.")),
        l => Ok(l.to_string()),
    }
}

/// An address without a port gets the usual one. None if it can't be one.
fn with_port(target: &str) -> Option<String> {
    use std::net::{IpAddr, SocketAddr};
    // Which kind of route it is makes no difference to pairing.
    let target = target.strip_prefix("vpn:").unwrap_or(target);
    if target.parse::<SocketAddr>().is_ok() {
        return Some(target.into());
    }
    let bare = target
        .strip_prefix('[')
        .and_then(|t| t.strip_suffix(']'))
        .unwrap_or(target);
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return Some(SocketAddr::from((ip, options::PORT)).to_string());
    }
    let (host, port) = match target.split_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (target, options::PORT),
    };
    let fits = |c: char| c.is_alphanumeric() || matches!(c, '-' | '.' | '_');
    // All digits and dots is an address with a mistake in it.
    let is_name = host.chars().all(fits) && host.contains(char::is_alphabetic);
    is_name.then(|| format!("{host}:{port}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_link_waits_for_its_own_device() {
        let id = |n| DeviceId([n; 32]);
        let device = |n: u8, name: &str| {
            json!({ "id": id(n), "name": name, "platform": "Linux", "state": "connected",
                    "paused": false, "has_older_clip": false })
        };
        let view = json!({
            "me": id(0), "name": "me", "paused": false, "clipboard": "Allowed",
            "devices": [device(1, "old"), device(2, "other"), device(3, "from the link")],
            "nearby": [], "notices": [],
        });
        let view = serde_json::from_value(view).unwrap();
        let since = |wanted| paired_since(&[id(1)], wanted, &view).map(String::as_str);
        assert_eq!(since(Some(id(3))), Some("from the link"));
        assert_eq!(since(Some(id(4))), None);
        // A code doesn't say whose it is.
        assert_eq!(since(None), Some("other"));
    }

    #[test]
    fn addresses_get_the_usual_port() {
        for (given, want) in [
            ("192.168.1.4", "192.168.1.4:48653"),
            ("192.168.1.4:5", "192.168.1.4:5"),
            ("fd00::1", "[fd00::1]:48653"),
            ("[fd00::1]", "[fd00::1]:48653"),
            ("[fd00::1]:5", "[fd00::1]:5"),
            ("studio.local", "studio.local:48653"),
            ("studio.local:5", "studio.local:5"),
            ("vpn:100.64.0.1", "100.64.0.1:48653"),
            ("vpn:100.64.0.1:5", "100.64.0.1:5"),
            ("vpn:[fd7a::1]:5", "[fd7a::1]:5"),
        ] {
            assert_eq!(with_port(given).as_deref(), Some(want));
        }
        for wrong in [
            "",
            "vpn:",
            ":5",
            "1.2.3",
            "1.2.3.4:99999",
            "a:b:c",
            "two words",
            "123456",
        ] {
            assert_eq!(with_port(wrong), None, "{wrong}");
        }
    }
}
