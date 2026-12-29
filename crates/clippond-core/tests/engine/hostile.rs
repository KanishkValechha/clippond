//! Wrong keys, and peers that are broken or hostile.

use crate::raw::{Raw, clip_of, key, with_raw};
use crate::*;
use clippond_core::{
    identity::Identity,
    testing::{Mode, accept_as, connect_as},
    wire::{self, Msg},
};
use std::net::SocketAddr;

#[tokio::test(start_paused = true)]
async fn the_right_certificate_with_the_wrong_key_is_refused_both_ways() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start(0).await;
    let host = lab.host(1);
    let (beta, thief) = (key(&lab, 1), Identity::generate());

    // Dialling in. In TLS 1.3 the client learns of it on its first read.
    let io = host
        .dial(format!("10.0.0.1:{PORT}").parse().unwrap())
        .await
        .unwrap();
    let refused = match connect_as(io, &beta, &thief, a.id).await {
        Err(_) => true,
        Ok(s) => Raw::new(s).read().await.is_err(),
    };
    assert!(refused);

    // Answering. A dials B's address and must not speak to the thief.
    let mut l = host.listen(([0, 0, 0, 0], PORT).into()).await.unwrap();
    let (io, _) = timeout(secs(15), l.accept()).await.unwrap().unwrap();
    assert!(accept_as(io, &beta, &thief, a.id).await.is_err());
    sleep(secs(1)).await;
    assert_ne!(a.view().devices[0].state, DeviceState::Connected);

    // The same steps with the right key work, so it was the key.
    let (io, _) = timeout(secs(15), l.accept()).await.unwrap().unwrap();
    let mut raw = Raw::new(accept_as(io, &beta, &beta, a.id).await.unwrap());
    raw.write(Msg::Hello(wire::Hello {
        name: "beta".into(),
        session: 1,
        ..Default::default()
    }))
    .await;
    a.until("connecting", secs(1), |v| {
        v.devices[0].state == DeviceState::Connected
    })
    .await;
}

/// It ends up on the screen, and older versions don't say it.
#[tokio::test(start_paused = true)]
async fn a_device_says_its_version_or_nothing() {
    let (_lab, a, b, host, me) = with_raw().await;
    let ours = Some(env!("CARGO_PKG_VERSION").to_string());
    assert_eq!((&a.sees(&b).version, &b.sees(&a).version), (&ours, &ours));
    for (session, says, shown) in [
        (1, "9.8.7", Some("9.8.7")),
        (2, "", None),
        (3, "9.8.7, get it at example.com", None),
    ] {
        let hello = wire::Hello {
            name: "raw".into(),
            session,
            version: says.into(),
            ..Default::default()
        };
        let _raw = Raw::greet(&host, &me, &a, hello).await;
        a.until("its version", secs(1), |v| {
            let raw = find(v, me.id).unwrap();
            raw.state == DeviceState::Connected && raw.version.as_deref() == shown
        })
        .await;
    }
}

/// An update waits until no clip is on its way, and mustn't wait for ever.
#[tokio::test(start_paused = true)]
async fn a_device_that_only_promises_a_clip_keeps_nobody_busy() {
    let (_lab, a, _b, host, me) = with_raw().await;
    let mut raw = Raw::connect(&host, &me, &a, false).await;
    let mut bulk = Raw::connect(&host, &me, &a, true).await;
    let mut stays_busy = async |bulk: &mut Raw, what: &str| {
        assert!(a.engine.is_busy(), "{what}");
        for _ in 0..6 {
            assert!(raw.answers().await && bulk.answers().await, "{what}");
            sleep(secs(1)).await;
        }
        a.engine.is_busy()
    };
    // Nobody confirms this one, although both connections are fine.
    a.copy("ours");
    sleep(ms(500)).await;
    assert!(!stays_busy(&mut bulk, "one was sent").await);
    let large = ClipData::png(png(1_000_000, 1));
    let promise = Msg::Clip(clip_of(me.id, &large, 0).1);
    bulk.write(promise).await;
    sleep(ms(100)).await;
    assert!(!stays_busy(&mut bulk, "one is announced").await);
}

#[tokio::test(start_paused = true)]
async fn an_unknown_key_is_refused_before_any_message() {
    let (_lab, a, b, host, _) = with_raw().await;
    let stranger = Identity::generate();
    let io = host
        .dial(format!("10.0.0.1:{PORT}").parse().unwrap())
        .await
        .unwrap();
    let mut raw = Raw::new(connect_as(io, &stranger, &stranger, a.id).await.unwrap());
    let data = ClipData::text("from a stranger");
    let mut c = clip_of(a.id, &data, 0).1;
    c.inline = Some(Bytes::from_static(b"from a stranger"));
    raw.write(Msg::Hello(wire::Hello {
        name: "x".into(),
        ..Default::default()
    }))
    .await;
    raw.write(Msg::Clip(c)).await;
    // Not even a greeting comes back, only the alert.
    let e = raw.read().await.unwrap_err();
    assert!(e.to_string().contains("AccessDenied"), "{e}");
    sleep(secs(1)).await;
    assert_eq!(
        (a.arrivals(), b.arrivals(), a.view().devices.len()),
        (0, 0, 2)
    );
}

#[tokio::test(start_paused = true)]
async fn garbage_ends_only_the_connection_it_came_on() {
    let (_lab, a, b, host, me) = with_raw().await;
    let too_long = ((wire::MAX_FRAME + 1) as u32).to_be_bytes();
    let mut junk = 40u32.to_be_bytes().to_vec();
    junk.extend([0xff; 40]);
    let mut control = Raw::connect(&host, &me, &a, false).await;
    for bad in [&too_long[..], &u32::MAX.to_be_bytes(), &junk] {
        let mut bulk = Raw::connect(&host, &me, &a, true).await;
        assert!(bulk.answers().await);
        bulk.bytes(bad).await;
        assert!(!bulk.answers().await, "it should have hung up");
        assert!(control.answers().await, "the other connection is innocent");
    }
    // An empty frame and a message from the future are no reason to hang up.
    control.bytes(&0u32.to_be_bytes()).await;
    control.bytes(&[0, 0, 0, 3, 0x9a, 0x06, 0]).await;
    assert!(control.answers().await);
    assert_eq!(a.sees(&b).state, DeviceState::Connected);
    a.copy("unharmed");
    b.until_text("unharmed", ms(50)).await;
}

#[tokio::test(start_paused = true)]
async fn nobody_can_point_us_at_ourselves() {
    let lab = Lab::new(&["alpha", "raw"], false);
    let (host, me) = (lab.host(1), key(&lab, 1));
    let a = lab.start(0).await;
    let mut raw = Raw::connect(&host, &me, &a, false).await;
    let bad = [
        "127.0.0.1",
        "[::1]",
        "[::ffff:127.0.0.1]",
        "0.0.0.0",
        "169.254.0.9",
        "224.0.0.251",
    ];
    let addrs = bad.iter().map(|ip| format!("{ip}:{PORT}")).collect();
    raw.write(Msg::Status(wire::Status {
        paused: false,
        name: "raw".into(),
        addrs,
    }))
    .await;
    assert!(raw.answers().await);
    drop(raw);
    a.until_state_of(me.id, DeviceState::NotReachable, secs(30))
        .await;
    let before = a.host.dials();
    a.send(Command::NetworkChanged);
    sleep(secs(60)).await;
    assert_eq!(a.host.dials(), before);
    // One good address among them is used.
    let mut raw = Raw::connect(&host, &me, &a, false).await;
    let addrs = vec![format!("127.0.0.1:{PORT}"), format!("10.0.0.2:{PORT}")];
    raw.write(Msg::Status(wire::Status {
        paused: false,
        name: "raw".into(),
        addrs,
    }))
    .await;
    assert!(raw.answers().await);
    drop(raw);
    sleep(secs(10)).await;
    assert!(a.host.dials() > before);
}

#[tokio::test(start_paused = true)]
async fn a_peer_that_keeps_hanging_up_is_not_dialled_in_a_tight_loop() {
    hangs_up(0).await;
}

#[tokio::test(start_paused = true)]
async fn nor_is_one_that_keeps_restarting() {
    hangs_up(1).await;
}

/// Each connection claims a session `step` later than the last.
async fn hangs_up(step: u64) {
    let lab = Lab::new(&["alpha", "beta"], false);
    let host = lab.host(1);
    let beta = key(&lab, 1);
    let mut l = host.listen(([0, 0, 0, 0], PORT).into()).await.unwrap();
    let a = lab.start(0).await;
    let answer = async {
        let mut session = 1;
        loop {
            session += step;
            let (io, _) = l.accept().await.unwrap();
            let Ok(s) = accept_as(io, &beta, &beta, a.id).await else {
                continue;
            };
            let hello = wire::Hello {
                name: "beta".into(),
                session,
                ..Default::default()
            };
            let mut raw = Raw::new(s);
            raw.write(Msg::Hello(hello)).await;
            let _ = raw.read().await;
            raw.bytes(&[0xff; 8]).await;
        }
    };
    let _ = timeout(secs(60), answer).await;
    let dials = a.host.dials();
    println!("{dials} dials in a minute");
    assert!(dials < 60, "{dials} dials in a minute");
}

/// The haste after losing a device is for one that isn't there.
#[tokio::test(start_paused = true)]
async fn one_that_hangs_up_or_refuses_us_meets_growing_waits() {
    for refuses in [false, true] {
        let lab = Lab::new(&["alpha", "beta"], false);
        let (host, beta) = (lab.host(1), key(&lab, 1));
        let mut l = host.listen(([0, 0, 0, 0], PORT).into()).await.unwrap();
        let a = lab.start(0).await;
        let answer = async {
            loop {
                let (io, _) = l.accept().await.unwrap();
                if refuses {
                    // As if it had never met alpha.
                    let _ = accept_as(io, &beta, &beta, beta.id).await;
                }
            }
        };
        let _ = timeout(secs(30), answer).await;
        let dials = a.host.dials();
        println!("refuses: {refuses}, {dials} dials in 30 seconds");
        assert!((5..=10).contains(&dials), "{dials}");
    }
}

/// That can be an accident, and the time before it doesn't count against it.
#[tokio::test(start_paused = true)]
async fn hanging_up_once_after_a_long_cut_costs_little() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let host = lab.host(1);
    let mut l = host.listen(([0, 0, 0, 0], PORT).into()).await.unwrap();
    let line = lab.net.route("10.0.0.1", "10.0.0.2");
    line.set_mode(Mode::Dropping);
    let _a = lab.start(0).await;
    sleep(secs(25)).await;
    line.set_mode(Mode::Open);
    drop(timeout(secs(2), l.accept()).await.expect("a call").unwrap());
    let start = Instant::now();
    timeout(secs(3), l.accept())
        .await
        .expect("another one")
        .unwrap();
    println!("called again after {:?}", start.elapsed());
}

#[tokio::test(start_paused = true)]
async fn a_flood_from_one_address_is_ignored() {
    let (lab, a, b, host, _) = with_raw().await;
    let to: SocketAddr = format!("10.0.0.1:{PORT}").parse().unwrap();
    let mut alerts = 0;
    for _ in 0..60 {
        let stranger = Identity::generate();
        let io = host.dial(to).await.unwrap();
        // Later ones are dropped before the handshake costs anything.
        if let Ok(s) = connect_as(io, &stranger, &stranger, a.id).await {
            let e = Raw::new(s).read().await.unwrap_err();
            alerts += u32::from(e.to_string().contains("AccessDenied"));
        }
    }
    // The last failure is counted just after its alert is read.
    assert!((30..=32).contains(&alerts), "{alerts}");

    // Silent connections from elsewhere hold every place, but not for long.
    let other = lab.net.host(&["10.0.0.200"]);
    let mut held = Vec::new();
    for _ in 0..40 {
        held.push(other.dial(to).await.unwrap());
    }
    a.copy("still here");
    b.until_text("still here", ms(50)).await;
    a.host.routes()[0].cut();
    a.until_state(&b, DeviceState::Connected, secs(10)).await;
}

/// A restarted device has a new session. Its old connections lead nowhere, even
/// if nobody has said so yet.
#[tokio::test(start_paused = true)]
async fn a_restart_is_noticed_before_the_old_connections_time_out() {
    let (_lab, a, _b, host, me) = with_raw().await;
    let of = |session, bulk| wire::Hello {
        name: "raw".into(),
        session,
        bulk,
        ..Default::default()
    };
    let mut old = Raw::greet(&host, &me, &a, of(1, false)).await;
    let mut old_bulk = Raw::greet(&host, &me, &a, of(1, true)).await;
    assert!(old.answers().await && old_bulk.answers().await);
    a.copy("to the old one");
    let mut new = Raw::greet(&host, &me, &a, of(2, false)).await;
    sleep(ms(10)).await;
    // What the old process was sent, the new one has never seen.
    let text = async {
        loop {
            if let Msg::Clip(c) = new.read().await.unwrap() {
                return c.inline.unwrap();
            }
        }
    };
    assert_eq!(timeout(ms(50), text).await.unwrap(), "to the old one");
    assert!(!old.answers().await && !old_bulk.answers().await);
    assert!(new.answers().await);
}
