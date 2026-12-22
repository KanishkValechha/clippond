//! What comes too late, or from a connection that no longer counts, changes
//! nothing any more.

use crate::{hostile::*, *};
use clipsync_core::{
    identity::Identity,
    testing::{accept_as, connect_as},
    wire::{self, AckKind, Msg, Refusal},
};
use std::net::SocketAddr;

fn at(ip: &str) -> SocketAddr {
    format!("{ip}:{PORT}").parse().unwrap()
}
fn greeting(session: u64, bulk: bool, paused: bool) -> wire::Hello {
    wire::Hello {
        name: "raw".into(),
        session,
        bulk,
        paused,
        ..Default::default()
    }
}
fn status(name: &str, paused: bool) -> Msg {
    Msg::Status(wire::Status {
        paused,
        name: name.into(),
        addrs: Vec::new(),
    })
}
async fn next_clip(raw: &mut Raw) -> wire::Clip {
    loop {
        if let Msg::Clip(c) = raw.read().await.unwrap() {
            return c;
        }
    }
}

/// Alpha's clip got a later stamp while it was on its way, and goes again. That
/// the device once had it with the earlier stamp settles nothing, as it may hold
/// something from between the two by now.
#[tokio::test(start_paused = true)]
async fn an_answer_to_an_earlier_stamp_settles_nothing() {
    for (kind, done) in [
        (AckKind::Received, Delivery::Received),
        (AckKind::Applied, Delivery::OnClipboard),
    ] {
        let (_lab, a, _b, host, me) = with_raw().await;
        let mut raw = Raw::connect(&host, &me, &a, false).await;
        let ack = |c: &wire::Clip| {
            Msg::Ack(wire::Ack {
                id: c.id.clone(),
                kind: kind as i32,
                refusal: Refusal::None as i32,
                stamp_ms: c.stamp_ms,
                stamp_counter: c.stamp_counter,
            })
        };
        a.copy("x");
        let first = next_clip(&mut raw).await;
        let clock_ms = a.clock.wall_ms() + 3_600_000;
        raw.write(Msg::Ping(wire::Ping {
            nonce: 1,
            clock_ms,
            clip: None,
        }))
        .await;
        let second = next_clip(&mut raw).await;
        assert!(second.id == first.id && second.stamp_ms > first.stamp_ms);
        let shown = || {
            let last = a.view().last.clone().unwrap();
            last.deliveries.iter().find(|(d, _)| *d == me.id).unwrap().1
        };
        raw.write(ack(&first)).await;
        assert!(raw.answers().await);
        assert!(matches!(shown(), Delivery::Sending { .. }), "{:?}", shown());
        raw.write(ack(&second)).await;
        assert!(raw.answers().await);
        assert_eq!(shown(), done);
    }
}

/// A heartbeat may overtake the answer. Whoever measures the speed must hear of
/// it all the same, and once.
#[tokio::test(start_paused = true)]
async fn a_heartbeat_can_confirm_a_clip() {
    let (_lab, a, _b, host, me) = with_raw().await;
    let mut raw = Raw::connect(&host, &me, &a, false).await;
    let mut events = a.engine.events();
    a.copy("x");
    let c = next_clip(&mut raw).await;
    let clip = wire::ClipState {
        id: c.id,
        stamp_ms: c.stamp_ms,
        stamp_counter: c.stamp_counter,
        ..Default::default()
    };
    for _ in 0..3 {
        let clip = Some(clip.clone());
        raw.write(Msg::Ping(wire::Ping {
            nonce: 1,
            clock_ms: 0,
            clip,
        }))
        .await;
    }
    assert!(raw.answers().await);
    let mut times = 0;
    while let Ok(e) = events.try_recv() {
        let by_raw = |p: Option<DeviceId>| p == Some(me.id);
        times += usize::from(
            matches!(e, Event::Trace { stage: Stage::Confirmed, peer, .. } if by_raw(peer)),
        );
    }
    assert_eq!(times, 1);
}

/// The sender knows its clip only by the stamp it gave it, not by the earlier one
/// that we take a stamp from the far future for.
#[tokio::test(start_paused = true)]
async fn an_answer_names_the_stamp_as_it_was_sent() {
    let (_lab, a, _b, host, me) = with_raw().await;
    let mut raw = Raw::connect(&host, &me, &a, false).await;
    let (meta, _) = clip_of(me.id, &ClipData::text("x"), u64::MAX / 2);
    let clip = meta.to_wire(0, Some("x".into()));
    raw.write(Msg::Clip(clip.clone())).await;
    loop {
        if let Msg::Ack(k) = raw.read().await.unwrap() {
            assert_eq!(
                (k.stamp_ms, k.stamp_counter),
                (clip.stamp_ms, clip.stamp_counter)
            );
            if k.kind == AckKind::Applied as i32 {
                return;
            }
        }
    }
}

/// The greeting on a connection for large clips was on its way when the device
/// paused. What it says on the control connection is newer.
#[tokio::test(start_paused = true)]
async fn a_bulk_greeting_says_nothing_new() {
    let (_lab, a, _b, host, me) = with_raw().await;
    let mut raw = Raw::connect(&host, &me, &a, false).await;
    for paused in [true, false] {
        raw.write(status("new name", paused)).await;
        assert!(raw.answers().await);
        let mut bulk = Raw::greet(&host, &me, &a, greeting(7, true, !paused)).await;
        assert!(bulk.answers().await);
        let shown = find(&a.view(), me.id).unwrap().clone();
        assert_eq!((shown.paused, &shown.name[..]), (paused, "new name"));
    }
}

/// A device that says it is paused has stopped sending halfway, whichever way it
/// says so.
#[tokio::test(start_paused = true)]
async fn a_greeting_that_says_paused_ends_what_was_arriving() {
    let (_lab, a, _b, host, me) = with_raw().await;
    let _first = Raw::connect(&host, &me, &a, false).await;
    let mut bulk = Raw::connect(&host, &me, &a, true).await;
    let image = png(200 << 10, 1);
    bulk.write(Msg::Clip(
        clip_of(me.id, &ClipData::png(image.clone()), 1).1,
    ))
    .await;
    let part = |i: usize| {
        let at = i * wire::CHUNK;
        let data = image.slice(at..image.len().min(at + wire::CHUNK));
        Msg::Chunk(wire::Chunk {
            offset: at as u64,
            data,
        })
    };
    bulk.write(part(0)).await;
    assert!(bulk.answers().await);
    let mut second = Raw::greet(&host, &me, &a, greeting(7, false, true)).await;
    assert!(second.answers().await);
    bulk.write(part(1)).await;
    assert!(bulk.answers().await);
    sleep(secs(1)).await;
    assert_eq!(a.arrivals(), 0);
}

/// The device takes a large clip and keeps talking, but never says that any of
/// it has arrived, or claims to have more than was sent.
#[tokio::test(start_paused = true)]
async fn talking_is_not_the_same_as_taking_a_clip() {
    for lies in [false, true] {
        let (_lab, a, _b, host, me) = with_raw().await;
        let mut control = Raw::connect(&host, &me, &a, false).await;
        let mut bulk = Raw::connect(&host, &me, &a, true).await;
        let fine = tokio::spawn(async move {
            while let Ok(m) = control.read().await {
                if let Msg::Ping(p) = m {
                    // It says nothing about what it holds.
                    control
                        .write(Msg::Pong(wire::Ping { clip: None, ..p }))
                        .await;
                }
            }
        });
        a.clip.user_copy(ClipData::png(png(8 << 20, 1)));
        while !matches!(bulk.read().await.unwrap(), Msg::Chunk(_)) {}
        let start = Instant::now();
        let mut open = true;
        while open && start.elapsed() < secs(30) {
            let p = wire::Ping {
                nonce: u64::MAX,
                clock_ms: 0,
                clip: None,
            };
            bulk.write(if lies { Msg::Pong(p) } else { Msg::Ping(p) })
                .await;
            let end = Instant::now() + ms(500);
            while let Ok(r) = tokio::time::timeout_at(end, bulk.read()).await {
                open &= r.is_ok();
                if !open {
                    break;
                }
            }
            let last = a.view().last.clone().unwrap();
            let shown = last.deliveries.iter().find(|(d, _)| *d == me.id).unwrap().1;
            assert!(
                !matches!(shown, Delivery::Sending { sent: 1.., .. }),
                "{shown:?}"
            );
        }
        let took = start.elapsed();
        println!("given up after {took:?}");
        assert!((secs(4)..secs(7)).contains(&took), "{took:?}");
        assert_eq!(
            find(&a.view(), me.id).unwrap().state,
            DeviceState::Connected
        );
        fine.abort();
    }
}

/// The device restarted. What its old process sent last is still being read
/// from a connection that was closing at that moment.
#[tokio::test(start_paused = true)]
async fn an_old_process_has_no_say_once_there_is_a_new_one() {
    let (_lab, a, b, host, me) = with_raw().await;
    let mut old = Vec::new();
    // More than alpha keeps, so that it is saying goodbye to the first of them.
    for _ in 0..4 {
        old.push(Raw::greet(&host, &me, &a, greeting(1, false, false)).await);
    }
    let mut new = Raw::greet(&host, &me, &a, greeting(2, false, false)).await;
    a.copy("alpha's");
    b.until_text("alpha's", ms(50)).await;
    let clock_ms = a.clock.wall_ms() + 3_600_000;
    for raw in &mut old {
        raw.write(status("old name", true)).await;
        raw.write(Msg::Ping(wire::Ping {
            nonce: 1,
            clock_ms,
            clip: None,
        }))
        .await;
        let (_, mut c) = clip_of(me.id, &ClipData::text("old text"), 1);
        c.inline = Some(Bytes::from_static(b"old text"));
        raw.write(Msg::Clip(c)).await;
    }
    sleep(ms(50)).await;
    assert!(new.answers().await);
    let shown = find(&a.view(), me.id).unwrap().clone();
    assert_eq!((shown.paused, &shown.name[..]), (false, "raw"));
    assert_eq!(a.text(), "alpha's");
}

/// The time by a device's shared clock, as it tells everybody.
async fn time_of(raw: &mut Raw) -> u64 {
    raw.write(Msg::Ping(wire::Ping {
        nonce: 77,
        clock_ms: 0,
        clip: None,
    }))
    .await;
    loop {
        if let Msg::Pong(p) = raw.read().await.unwrap()
            && p.nonce == 77
        {
            return p.clock_ms;
        }
    }
}

/// The user removed the device while it was still greeting us. Then nothing it
/// says counts, not even the time.
#[tokio::test(start_paused = true)]
async fn a_greeting_after_the_removal_changes_nothing() {
    let lab = Lab::new(&["alpha", "watcher", "raw"], false);
    let a = lab.start(0).await;
    let mut watcher = Raw::connect(&lab.host(1), &key(&lab, 1), &a, false).await;
    let (host, me) = (lab.host(2), key(&lab, 2));
    let io = host.dial(at("10.0.0.1")).await.unwrap();
    let mut raw = Raw::new(connect_as(io, &me, &me, a.id).await.unwrap());
    assert!(matches!(raw.read().await.unwrap(), Msg::Hello(_)));
    a.send(Command::RemoveDevice {
        device: me.id,
        and_introduced: false,
    });
    a.until("the removal", secs(1), |v| find(v, me.id).is_none())
        .await;
    let clock_ms = a.clock.wall_ms() + 3_600_000;
    raw.write(Msg::Hello(wire::Hello {
        clock_ms,
        ..greeting(1, false, false)
    }))
    .await;
    sleep(ms(50)).await;
    let now = time_of(&mut watcher).await;
    assert!(
        now < a.clock.wall_ms() + 1000,
        "{} ms ahead",
        now - a.clock.wall_ms()
    );
}

/// Beta's computer answers, but not as beta would. What each call gets is told
/// by `plan`, and once that is over nobody answers.
async fn answers_badly(host: Arc<MemHost>, beta: Identity, plan: Vec<bool>) {
    let mut l = host.listen(([0, 0, 0, 0], PORT).into()).await.unwrap();
    let nobody = Identity::generate().id;
    let mut held = Vec::new();
    let mut plan = plan.into_iter();
    loop {
        let (io, _) = l.accept().await.unwrap();
        match plan.next() {
            // As one that doesn't know us.
            Some(true) => assert!(accept_as(io, &beta, &beta, nobody).await.is_err()),
            Some(false) => drop(io),
            None => held.push(io),
        }
    }
}

fn untrusted(v: &View) -> bool {
    v.devices[0]
        .reason
        .as_ref()
        .is_some_and(|r| r.contains("no longer trusts"))
}

/// A device that was only just paired can refuse us once. That is the same with
/// two routes to it, which are tried together, and with other trouble between.
#[tokio::test(start_paused = true)]
async fn one_refusal_is_not_the_end_of_trust() {
    for (vpn, plan, says_so) in [
        (false, vec![true], false),
        (true, vec![true, true], false),
        (false, vec![true, false, true, false, true], false),
        (false, vec![true, true], true),
        (true, vec![true, true, true, true], true),
        (false, vec![false, true, false, true, true], true),
    ] {
        let lab = Lab::new(&["alpha", "beta"], vpn);
        let calls = tokio::spawn(answers_badly(lab.host(1), key(&lab, 1), plan.clone()));
        let a = lab.start(0).await;
        let mut seen = false;
        for _ in 0..600 {
            sleep(ms(100)).await;
            seen |= untrusted(&a.view());
        }
        assert_eq!(seen, says_so, "vpn: {vpn}, {plan:?}");
        assert!(!calls.is_finished());
        calls.abort();
    }
}
