//! Clips, times and answers that are wrong, late or made up.

use crate::raw::{Raw, clip_of, key, with_raw};
use crate::*;
use clipsync_clipboard::Format;
use clipsync_core::{
    api::RefusedBecause,
    clip::ClipMeta,
    testing::connect_as,
    wire::{self, Msg},
};

#[tokio::test(start_paused = true)]
async fn damaged_clips_are_refused() {
    let (_lab, a, _b, host, me) = with_raw().await;
    let mut control = Raw::connect(&host, &me, &a, false).await;
    let mut bulk = Raw::connect(&host, &me, &a, true).await;
    let damaged = (wire::AckKind::Refused as i32, wire::Refusal::Damaged as i32);

    let (meta, mut c) = clip_of(me.id, &ClipData::text("right"), 1);
    c.inline = Some(Bytes::from_static(b"wrong"));
    control.write(Msg::Clip(c)).await;
    let ack = control.ack_for(meta.id).await;
    assert_eq!((ack.kind, ack.refusal), damaged);

    let image = png(300 << 10, 1);
    let (meta, c) = clip_of(me.id, &ClipData::png(image.clone()), 2);
    for flip in [true, false] {
        bulk.write(Msg::Clip(c.clone())).await;
        let mut bytes = image.to_vec();
        bytes[200_000] ^= u8::from(flip);
        for (i, part) in bytes.chunks(wire::CHUNK).enumerate() {
            let offset = (i * wire::CHUNK) as u64;
            let data = Bytes::copy_from_slice(part);
            bulk.write(Msg::Chunk(wire::Chunk { offset, data })).await;
        }
        let ack = bulk.ack_for(meta.id).await;
        if flip {
            assert_eq!((ack.kind, ack.refusal), damaged);
            assert_eq!(a.arrivals(), 0);
        } else {
            // The same clip undamaged is still welcome.
            assert_ne!(ack.kind, damaged.0);
        }
    }
    a.until_clip("the image", secs(1), |c| c.get(Format::Png) == Some(&image))
        .await;

    // A chunk in the wrong place means the two sides disagree. Start again.
    let (_, c) = clip_of(me.id, &ClipData::png(png(300 << 10, 2)), 3);
    bulk.write(Msg::Clip(c)).await;
    bulk.write(Msg::Chunk(wire::Chunk {
        offset: 5,
        data: Bytes::from_static(b"x"),
    }))
    .await;
    assert!(!bulk.answers().await);
    assert!(control.answers().await);
}

#[tokio::test(start_paused = true)]
async fn an_older_stamp_never_wins_however_young_the_clip_claims_to_be() {
    let (_lab, a, _b, host, me) = with_raw().await;
    let mut control = Raw::connect(&host, &me, &a, false).await;
    a.copy("mine");
    let data = ClipData::text("theirs");
    let (mut meta, _) = clip_of(me.id, &data, 0);
    meta.stamp.ms = 1000;
    // The second time its ID is known, which changes nothing.
    for _ in 0..2 {
        let c = meta.to_wire(0, Some(Bytes::from_static(b"theirs")));
        control.write(Msg::Clip(c)).await;
        let ack = control.ack_for(meta.id).await;
        assert_eq!(ack.refusal, wire::Refusal::Older as i32);
    }
    assert_eq!(a.text(), "mine");
}

#[tokio::test(start_paused = true)]
async fn a_stamp_from_the_far_future_silences_nobody() {
    const YEAR: u64 = 365 * 24 * 3600 * 1000;
    // Beta's clock has forgotten everything since 1970.
    for dead_clock in [false, true] {
        let lab = Lab::new(&["alpha", "beta", "raw"], false);
        let a = lab.start(0).await;
        let skew = if dead_clock {
            -(a.clock.wall_ms() as i64)
        } else {
            0
        };
        let b = lab.start_with(1, skew, |_| {}).await;
        meet(&[&a, &b]).await;
        let (host, me) = (lab.host(2), key(&lab, 2));
        let mut raw = Raw::connect(&host, &me, &a, false).await;
        let now = a.clock.wall_ms();
        let stamps = [
            (now, u32::MAX, false),
            (now + 2 * YEAR, 1 << 20, true),
            (now + 11 * YEAR, 0, true),
            (now + 99 * YEAR, 0, true),
            // More than anybody follows at once, again and again.
            (now + 1000 * YEAR, 0, true),
            (u64::MAX, 0, true),
            (u64::MAX, 1 << 20, true),
            (u64::MAX, u32::MAX, false),
        ];
        for (i, (at, counter, let_in)) in stamps.into_iter().enumerate() {
            raw.write(Msg::Ping(wire::Ping {
                nonce: 1,
                clock_ms: at,
                clip: None,
            }))
            .await;
            let text = format!("hostile {i}");
            let (mut meta, _) = clip_of(me.id, &ClipData::text(&text), 0);
            (meta.stamp.ms, meta.stamp.counter) = (at, counter);
            let c = meta.to_wire(0, Some(text.clone().into()));
            raw.write(Msg::Clip(c)).await;
            let refused = raw.ack_for(meta.id).await.kind == wire::AckKind::Refused as i32;
            assert_eq!(refused, !let_in, "{at} {counter}");
            sleep(ms(20)).await;
            assert_eq!(a.text() == text, let_in);
            for (from, to) in [(&a, &b), (&b, &a), (&a, &b)] {
                let text = format!("{i} from {}", from.view().name);
                from.copy(&format!("{text} first"));
                from.copy(&text);
                to.until_text(&text, ms(50)).await;
            }
            // Sometimes long enough for the next step, and sometimes not.
            for _ in 0..i * 2 {
                sleep(secs(1)).await;
                assert!(raw.answers().await);
            }
        }
    }
}

/// While beta is away, a hostile device tells alpha a time as late as alpha will
/// believe, for a minute. Alpha's clock is then where beta can't follow at once,
/// and perhaps not even by the first step, as its own is a little behind.
#[tokio::test(start_paused = true)]
async fn a_made_up_time_does_not_part_the_others() {
    const LEAP: u64 = 100 * 365 * 24 * 3600 * 1000;
    for (minutes, behind) in [(0, 0), (0, 500), (0, 3_600_000), (1, 500), (1, 3_600_000)] {
        let lab = Lab::new(&["alpha", "beta", "raw"], false);
        let (a, b) = (lab.start(0).await, lab.start_with(1, -behind, |_| {}).await);
        meet(&[&a, &b]).await;
        a.copy("before");
        b.until_text("before", ms(50)).await;
        b.send(Command::Shutdown);
        timeout(secs(2), b.engine.stopped()).await.unwrap();
        b.host.power_off();

        let (host, me) = (lab.host(2), key(&lab, 2));
        let stamp_ms = a.clock.wall_ms() + LEAP - 100;
        let state = |stamp_ms| wire::ClipState {
            id: vec![9; 16],
            stamp_ms,
            private: true,
            ..Default::default()
        };
        let hello = wire::Hello {
            name: "raw".into(),
            session: 7,
            clip: Some(state(stamp_ms)),
            ..Default::default()
        };
        let mut raw = Raw::greet(&host, &me, &a, hello).await;
        for _ in 0..minutes * 60 {
            let clip = Some(state(u64::MAX));
            raw.write(Msg::Ping(wire::Ping {
                nonce: 1,
                clock_ms: u64::MAX,
                clip,
            }))
            .await;
            sleep(secs(1)).await;
        }
        assert!(raw.answers().await);
        drop(raw);
        a.send(Command::RemoveDevice {
            device: me.id,
            and_introduced: true,
        });

        let b = lab.start_with(1, -behind, |_| {}).await;
        meet(&[&a, &b]).await;
        a.copy("one way");
        b.until_text("one way", ms(50)).await;
        // It takes beta about as long to follow alpha as it took to lead alpha
        // there. Nothing copied meanwhile is lost.
        b.copy("the other way");
        a.until_text("the other way", secs(8 + minutes * 80)).await;
        for i in 0..5 {
            a.copy(&format!("a {i}"));
            b.until_text(&format!("a {i}"), ms(50)).await;
            b.copy(&format!("b {i}"));
            a.until_text(&format!("b {i}"), ms(50)).await;
        }
    }
}

/// The greeting was sent before alpha stopped, and is read when it goes on. What
/// it says may have been true hours ago.
#[tokio::test(start_paused = true)]
async fn a_greeting_from_before_a_stop_does_not_count() {
    for announced in [false, true] {
        let (_lab, a, _b, host, me) = with_raw().await;
        let io = host
            .dial(format!("10.0.0.1:{PORT}").parse().unwrap())
            .await
            .unwrap();
        let mut raw = Raw::new(connect_as(io, &me, &me, a.id).await.unwrap());
        assert!(matches!(raw.read().await.unwrap(), Msg::Hello(_)));
        if announced {
            a.send(Command::DidWake);
            sleep(ms(10)).await;
        } else {
            a.clock.slept(secs(3600));
        }
        let hello = wire::Hello {
            name: "raw".into(),
            session: 7,
            ..Default::default()
        };
        raw.write(Msg::Hello(hello)).await;
        sleep(ms(10)).await;
        assert_ne!(
            find(&a.view(), me.id).unwrap().state,
            DeviceState::Connected
        );
        assert!(!raw.answers().await, "announced: {announced}");
        // The next one does.
        assert!(Raw::connect(&host, &me, &a, false).await.answers().await);
    }
}

/// Alpha learns that its clock is slow, so the clip it is sending gets a later
/// stamp and goes again. An answer to the first says nothing about the second.
#[tokio::test(start_paused = true)]
async fn an_answer_counts_only_for_the_stamp_it_names() {
    let (_lab, a, _b, host, me) = with_raw().await;
    let mut raw = Raw::connect(&host, &me, &a, false).await;
    let next_clip = async |raw: &mut Raw| loop {
        if let Msg::Clip(c) = raw.read().await.unwrap() {
            return c;
        }
    };
    let refuse = |c: &wire::Clip| {
        Msg::Ack(wire::Ack {
            id: c.id.clone(),
            kind: wire::AckKind::Refused as i32,
            refusal: wire::Refusal::Damaged as i32,
            stamp_ms: c.stamp_ms,
            stamp_counter: c.stamp_counter,
        })
    };
    let shown = || {
        let last = a.view().last.clone().unwrap();
        last.deliveries.iter().find(|(d, _)| *d == me.id).unwrap().1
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
    raw.write(refuse(&first)).await;
    assert!(raw.answers().await);
    assert!(matches!(shown(), Delivery::Sending { .. }), "{:?}", shown());
    raw.write(refuse(&second)).await;
    assert!(raw.answers().await);
    assert_eq!(
        shown(),
        Delivery::Refused {
            reason: RefusedBecause::Failed
        }
    );
}

/// The same the other way round. What has arrived so far has a stamp that no
/// longer counts, and may be on a connection that is no good.
#[tokio::test(start_paused = true)]
async fn a_clip_sent_again_with_a_later_stamp_starts_over() {
    let (_lab, a, _b, host, me) = with_raw().await;
    let mut control = Raw::connect(&host, &me, &a, false).await;
    let mut bulk = Raw::connect(&host, &me, &a, true).await;
    let image = png(300 << 10, 1);
    let (mut meta, c) = clip_of(me.id, &ClipData::png(image.clone()), 0);
    bulk.write(Msg::Clip(c)).await;
    let data = image.slice(..wire::CHUNK);
    bulk.write(Msg::Chunk(wire::Chunk { offset: 0, data }))
        .await;
    assert!(bulk.answers().await);
    let mut asked_after = async |meta: &ClipMeta| {
        control.write(Msg::Clip(meta.to_wire(0, None))).await;
        control
            .write(Msg::Ping(wire::Ping {
                nonce: 5,
                clock_ms: 0,
                clip: None,
            }))
            .await;
        loop {
            match control.read().await.unwrap() {
                Msg::Want(w) => return w.id == meta.id.0,
                Msg::Pong(p) if p.nonce == 5 => return false,
                _ => {}
            }
        }
    };
    assert!(!asked_after(&meta).await, "it is on its way");
    meta.stamp.ms += 10_000;
    assert!(asked_after(&meta).await);
}

/// A paused device takes nothing, even from one that ignores what it says.
#[tokio::test(start_paused = true)]
async fn a_paused_device_refuses_whatever_is_sent() {
    let (_lab, a, _b, host, me) = with_raw().await;
    let mut control = Raw::connect(&host, &me, &a, false).await;
    let mut bulk = Raw::connect(&host, &me, &a, true).await;
    a.send(Command::SetPaused { paused: true });
    a.until("pausing", secs(1), |v| v.paused).await;
    let paused = wire::Refusal::Paused as i32;

    let (meta, mut c) = clip_of(me.id, &ClipData::text("x"), 1);
    c.inline = Some(Bytes::from_static(b"x"));
    control.write(Msg::Clip(c)).await;
    assert_eq!(control.ack_for(meta.id).await.refusal, paused);

    // A large one is refused before it is sent, and after.
    let image = png(200 << 10, 1);
    let (meta, mut c) = clip_of(me.id, &ClipData::png(image.clone()), 2);
    bulk.write(Msg::Clip(c.clone())).await;
    assert_eq!(bulk.ack_for(meta.id).await.refusal, paused);
    a.send(Command::SetPaused { paused: false });
    a.until("resuming", secs(1), |v| !v.paused).await;
    c.stamp_ms += 1;
    bulk.write(Msg::Clip(c)).await;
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
    a.send(Command::SetPaused { paused: true });
    a.until("pausing", secs(1), |v| v.paused).await;
    assert_eq!(bulk.ack_for(meta.id).await.refusal, paused);
    bulk.write(part(1)).await;
    assert!(bulk.answers().await);
    sleep(secs(1)).await;
    assert_eq!(a.arrivals(), 0);
}

/// Half a clip is given up as soon as something later is on the clipboard, and
/// the sender hears of it without having sent the rest.
#[tokio::test(start_paused = true)]
async fn an_overtaken_transfer_is_refused_at_once() {
    let (_lab, a, b, host, me) = with_raw().await;
    let mut bulk = Raw::connect(&host, &me, &a, true).await;
    let image = png(300 << 10, 1);
    let (mut meta, _) = clip_of(me.id, &ClipData::png(image.clone()), 0);
    meta.stamp.ms = a.clock.wall_ms();
    bulk.write(Msg::Clip(meta.to_wire(0, None))).await;
    let data = image.slice(..wire::CHUNK);
    bulk.write(Msg::Chunk(wire::Chunk { offset: 0, data }))
        .await;
    assert!(bulk.answers().await);
    sleep(ms(10)).await;
    b.copy("later");
    let ack = timeout(ms(50), bulk.ack_for(meta.id))
        .await
        .expect("an answer");
    assert_eq!(ack.refusal, wire::Refusal::Older as i32);
}

/// The same clip may come by two connections, or twice by one.
#[tokio::test(start_paused = true)]
async fn a_repeated_clip_is_confirmed_and_not_written_again() {
    let (lab, a, b, host, me) = with_raw().await;
    lab.net.route("10.0.0.1", "10.0.0.2").set_delay(ms(5));
    let mut raw = Raw::connect(&host, &me, &a, false).await;
    let (meta, mut c) = clip_of(me.id, &ClipData::text("x"), 1);
    c.inline = Some(Bytes::from_static(b"x"));
    for _ in 0..3 {
        raw.write(Msg::Clip(c.clone())).await;
        let applied =
            async { while raw.ack_for(meta.id).await.kind != wire::AckKind::Applied as i32 {} };
        timeout(secs(1), applied).await.expect("confirmed");
    }
    assert_eq!((a.arrivals(), a.text()), (1, "x".into()));
    // Now something else is there, and nobody may say that this one still is.
    // Its stamp was years ahead, and nobody told B, but the next copy wins.
    sleep(ms(20)).await;
    b.copy("y");
    a.until_text("y", ms(50)).await;
    raw.write(Msg::Clip(c)).await;
    let ack = raw.ack_for(meta.id).await;
    assert_eq!(ack.refusal, wire::Refusal::Older as i32);
    assert_eq!((a.arrivals(), a.text()), (2, "y".into()));
}
