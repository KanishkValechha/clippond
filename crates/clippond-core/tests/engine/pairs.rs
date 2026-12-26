//! Pairing, introducing and removing devices.

use crate::*;
use clippond_core::{
    api::{PairingAttempt, PairingError},
    testing::Mode,
};

/// Devices that have never met.
async fn strangers(names: &[&str]) -> (Lab, Vec<Dev>) {
    let lab = Lab::new(names, false);
    let mut out = Vec::new();
    for i in 0..names.len() {
        std::fs::remove_file(lab.path(i).join("devices.json")).unwrap();
        out.push(lab.start(i).await);
    }
    (lab, out)
}

async fn offer_of(d: &Dev) -> (String, String) {
    d.send(Command::StartPairing);
    d.until("an offer", secs(1), |v| {
        v.pairing.as_ref().is_some_and(|p| p.code.is_some())
    })
    .await;
    let p = d.view().pairing.clone().unwrap();
    (p.link, p.code.expect("a code"))
}

async fn attempt(d: &Dev, c: Command) -> PairingAttempt {
    d.send(Command::CancelPairing);
    d.until("a clean slate", secs(1), |v| v.attempt.is_none())
        .await;
    d.send(c);
    d.until("a result", secs(20), |v| {
        v.attempt
            .as_ref()
            .is_some_and(|a| *a != PairingAttempt::Connecting)
    })
    .await;
    d.view().attempt.clone().unwrap()
}

fn with_code(code: &str) -> Command {
    Command::PairWithCode {
        target: format!("10.0.0.1:{PORT}"),
        code: code.into(),
    }
}
fn failed(why: PairingError) -> PairingAttempt {
    PairingAttempt::Failed { why }
}

#[tokio::test(start_paused = true)]
async fn pairing_by_link_and_by_code_introduces_everyone() {
    let (_lab, d) = strangers(&["alpha", "beta", "gamma"]).await;
    let (a, b, c) = (&d[0], &d[1], &d[2]);
    let (link, code) = offer_of(a).await;
    let done = attempt(b, Command::PairWithLink { link: link.clone() }).await;
    assert_eq!(
        done,
        PairingAttempt::Paired {
            device: a.id,
            name: "alpha".into()
        }
    );
    let took = a.until_state(b, DeviceState::Connected, secs(1)).await;
    println!("connected {took:?} after pairing");
    a.copy("hello");
    b.until_text("hello", ms(200)).await;

    // Success replaces the offer, and the old one is worth nothing.
    a.until("a new offer", secs(1), |v| {
        v.pairing
            .as_ref()
            .is_some_and(|p| p.link != link && p.code.is_some())
    })
    .await;
    assert_ne!(a.view().pairing.as_ref().unwrap().code, Some(code));
    let again = attempt(c, Command::PairWithLink { link }).await;
    assert_eq!(again, failed(PairingError::Expired));

    let code = a.view().pairing.as_ref().unwrap().code.clone().unwrap();
    let done = attempt(c, with_code(&code)).await;
    assert!(matches!(done, PairingAttempt::Paired { device, .. } if device == a.id));
    // B and C never paired by hand.
    meet(&[a, b, c]).await;
    assert!(b.has_notice(|n| matches!(n,
        NoticeKind::DeviceAdded { device, by: Some(by), by_id, .. }
            if *device == c.id && by == "alpha" && *by_id == Some(a.id))));
    c.copy("to both");
    a.until_text("to both", ms(100)).await;
    b.until_text("to both", ms(100)).await;
}

#[tokio::test(start_paused = true)]
async fn wrong_codes_cancel_the_code_until_pairing_is_started_again() {
    let (_lab, d) = strangers(&["alpha", "beta"]).await;
    let (a, b) = (&d[0], &d[1]);
    let (_, code) = offer_of(a).await;
    let wrong = if code == "000000" { "000001" } else { "000000" };
    for _ in 0..3 {
        let r = attempt(b, with_code(wrong)).await;
        assert!(matches!(r, PairingAttempt::Failed { .. }), "{r:?}");
    }
    a.until("no code", secs(1), |v| {
        v.pairing.as_ref().is_some_and(|p| p.code.is_none())
    })
    .await;
    assert_eq!(
        attempt(b, with_code(&code)).await,
        failed(PairingError::TooManyTries)
    );

    // The link is renewed and still works. The code stays gone.
    let old = a.view().pairing.clone().unwrap();
    a.until("renewal", secs(130), |v| {
        v.pairing
            .as_ref()
            .is_some_and(|p| p.link != old.link && p.expires_at_ms > old.expires_at_ms)
    })
    .await;
    assert_eq!(a.view().pairing.as_ref().unwrap().code, None);
    offer_of(a).await;
    a.send(Command::StopPairing);
    a.until("closed", secs(1), |v| v.pairing.is_none()).await;
    assert!(a.view().devices.is_empty() && b.view().devices.is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_offer_is_renewed_with_a_new_code() {
    let (_lab, d) = strangers(&["alpha", "beta"]).await;
    let (link, code) = offer_of(&d[0]).await;
    sleep(secs(121)).await;
    let new = d[0].view().pairing.clone().unwrap();
    assert!(new.link != link && new.code.is_some());
    let r = attempt(&d[1], Command::PairWithLink { link }).await;
    assert_eq!(r, failed(PairingError::Expired));
    if new.code != Some(code.clone()) {
        assert!(matches!(
            attempt(&d[1], with_code(&code)).await,
            PairingAttempt::Failed { .. }
        ));
    }
}

#[tokio::test(start_paused = true)]
async fn pairing_fails_plainly() {
    let (_lab, d) = strangers(&["alpha", "beta"]).await;
    let (a, b) = (&d[0], &d[1]);
    let (link, code) = offer_of(a).await;
    let own = attempt(a, Command::PairWithLink { link: link.clone() }).await;
    assert_eq!(own, failed(PairingError::ThisDevice));
    let bad = attempt(
        b,
        Command::PairWithLink {
            link: "https://example.com".into(),
        },
    )
    .await;
    assert_eq!(bad, failed(PairingError::BadLink));
    let nobody = Command::PairWithCode {
        target: "10.0.0.77:1".into(),
        code: code.clone(),
    };
    assert_eq!(attempt(b, nobody).await, failed(PairingError::Unreachable));
    a.send(Command::StopPairing);
    a.until("closed", secs(1), |v| v.pairing.is_none()).await;
    assert_eq!(
        attempt(b, with_code(&code)).await,
        failed(PairingError::NotReady)
    );
    assert_eq!(
        attempt(b, Command::PairWithLink { link }).await,
        failed(PairingError::NotReady)
    );
    assert!(a.view().devices.is_empty() && b.view().devices.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_removed_device_is_refused_by_all_and_stays_removed() {
    let lab = Lab::new(&["alpha", "beta", "gamma"], false);
    let d = lab.all().await;
    let (a, b, c) = (&d[0], &d[1], &d[2]);
    // B is away and still trusts C.
    b.host.set_mode(Mode::Down);
    a.until_lost(b, secs(1)).await;
    a.send(Command::RemoveDevice {
        device: c.id,
        and_introduced: false,
    });
    a.until("C gone", secs(1), |v| v.devices.len() == 1).await;
    // C hears it, and gives up all its pairings.
    c.until("knowing", secs(1), |v| v.devices.is_empty()).await;
    assert!(c.has_notice(|n| *n
        == NoticeKind::RemovedByOther {
            name: "alpha".into()
        }));

    b.host.set_mode(Mode::Open);
    b.until_state(a, DeviceState::Connected, secs(15)).await;
    b.until("C gone from B", secs(1), |v| v.devices.len() == 1)
        .await;
    assert!(b.has_notice(|n| matches!(n,
        NoticeKind::DeviceRemoved { name, by: Some(by), .. } if name == "gamma" && by == "alpha")));
    sleep(secs(60)).await;
    assert!(find(&a.view(), c.id).is_none(), "B must not bring C back");
    a.copy("not for C");
    b.until_text("not for C", ms(50)).await;
    c.copy("nor from C");
    sleep(secs(30)).await;
    assert_eq!((a.text(), c.arrivals()), ("not for C".into(), 0));
}

#[tokio::test(start_paused = true)]
async fn a_device_removed_while_offline_is_refused_and_told_why() {
    let lab = Lab::new(&["alpha", "beta", "gamma"], false);
    let d = lab.all().await;
    let (a, b, c) = (&d[0], &d[1], &d[2]);
    c.host.set_mode(Mode::Down);
    a.until_lost(c, secs(1)).await;
    a.send(Command::RemoveDevice {
        device: c.id,
        and_introduced: false,
    });
    b.until("C gone from B", secs(1), |v| v.devices.len() == 1)
        .await;
    c.host.set_mode(Mode::Open);
    c.until("being told", secs(15), |v| {
        v.devices.iter().all(|d| {
            d.state == DeviceState::NotReachable
                && d.reason
                    .as_ref()
                    .is_some_and(|r| r.contains("no longer trusts this device"))
        })
    })
    .await;
    assert_eq!(c.view().devices.len(), 2);
    a.copy("not for C");
    sleep(secs(30)).await;
    assert_eq!(c.arrivals(), 0);

    // Pairing again by hand brings it back everywhere.
    let (link, _) = offer_of(a).await;
    let r = attempt(c, Command::PairWithLink { link }).await;
    assert!(matches!(r, PairingAttempt::Paired { .. }), "{r:?}");
    meet(&[a, b, c]).await;
    c.copy("I am back");
    b.until_text("I am back", ms(100)).await;
}

#[tokio::test(start_paused = true)]
async fn being_removed_does_not_bring_others_back() {
    let lab = Lab::new(&["alpha", "beta", "delta", "epsilon"], false);
    let d = lab.all().await;
    let (a, b, c, e) = (&d[0], &d[1], &d[2], &d[3]);
    // Epsilon misses all of this and still trusts delta.
    e.host.set_mode(Mode::Down);
    b.until_lost(e, secs(1)).await;
    b.send(Command::RemoveDevice {
        device: c.id,
        and_introduced: false,
    });
    a.until("delta gone", secs(1), |v| find(v, c.id).is_none())
        .await;
    a.send(Command::RemoveDevice {
        device: b.id,
        and_introduced: false,
    });
    b.until("beta told", secs(1), |v| v.devices.is_empty())
        .await;
    a.host.set_mode(Mode::Down);

    lab.net.route("10.0.0.2", "10.0.0.4").set_mode(Mode::Open);
    let (link, _) = offer_of(e).await;
    let r = attempt(b, Command::PairWithLink { link }).await;
    assert!(matches!(r, PairingAttempt::Paired { .. }), "{r:?}");
    e.until("delta gone from epsilon too", secs(5), |v| {
        find(v, c.id).is_none()
    })
    .await;
    sleep(secs(10)).await;
    assert!(find(&b.view(), c.id).is_none());
    assert_eq!(b.sees(e).state, DeviceState::Connected);
}

#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn a_removal_the_disk_refused_is_kept_and_saved_later() {
    use std::{fs::Permissions, os::unix::fs::PermissionsExt};
    let lab = Lab::new(&["alpha", "beta"], false);
    let d = lab.all().await;
    let (a, b) = (&d[0], &d[1]);
    let dir = lab.path(0);
    let allow = |mode| std::fs::set_permissions(&dir, Permissions::from_mode(mode)).unwrap();
    let not_saved = |v: &View| v.notices.iter().any(|n| n.kind == NoticeKind::NotSaved);

    allow(0o500);
    a.send(Command::RemoveDevice {
        device: b.id,
        and_introduced: false,
    });
    a.until("owning up", secs(1), not_saved).await;
    // It is in force all the same, and nagging once is enough.
    let id = a
        .view()
        .notices
        .iter()
        .find(|n| n.kind == NoticeKind::NotSaved)
        .unwrap()
        .id;
    sleep(secs(30)).await;
    assert!(a.view().devices.is_empty());
    assert!(a.view().notices.iter().any(|n| n.id == id));

    allow(0o700);
    a.until("saving", secs(6), |v| !not_saved(v)).await;
    a.host.power_off();
    let a = lab.start(0).await;
    sleep(secs(15)).await;
    assert!(a.view().devices.is_empty());
}

/// Each step has its own limit. All of them together, with the handshake before,
/// may take longer than a stranger gets to prove who it is.
#[tokio::test(start_paused = true)]
async fn pairing_works_over_a_very_slow_line() {
    for by_link in [true, false] {
        let (lab, d) = strangers(&["alpha", "beta"]).await;
        let (a, b) = (&d[0], &d[1]);
        let (link, code) = offer_of(a).await;
        lab.net.route("10.0.0.1", "10.0.0.2").set_delay(ms(900));
        let c = if by_link {
            Command::PairWithLink { link }
        } else {
            with_code(&code)
        };
        let done = attempt(b, c).await;
        assert!(
            matches!(done, PairingAttempt::Paired { .. }),
            "{by_link}: {done:?}"
        );
        assert!(find(&a.view(), b.id).is_some());
    }
}

/// Two connections lead to it, and either may be the first to bring the news.
#[tokio::test(start_paused = true)]
async fn a_removed_device_is_told_whichever_connection_is_quicker() {
    let (_lab, a, b) = pair_up().await;
    a.copy("so that this connection has carried the most");
    b.until_text("so that this connection has carried the most", secs(1))
        .await;
    a.host.routes()[0].freeze_busiest();
    a.send(Command::RemoveDevice {
        device: b.id,
        and_introduced: false,
    });
    b.until("it learns that it was removed", secs(1), |v| {
        v.devices.is_empty()
    })
    .await;
    assert!(b.has_notice(|n| matches!(n, NoticeKind::RemovedByOther { .. })));
}
