//! Wrong keys, broken and hostile peers, and clipboards that misbehave.

use crate::*;
use clipsync_clipboard::{
    Access, Activity, ClipId, EventSink, Format, Generation, Limits, ReadError, WriteError,
    WriteOutcome, fake::Behaviour,
};
use clipsync_core::{
    api::{NotSent, RefusedBecause},
    clip::{ClipMeta, Stamp, content_hash, new_id},
    identity::Identity,
    net::BoxIo,
    testing::{Mode, accept_as, connect_as},
    wire::{self, Msg},
};
use std::{
    io,
    net::SocketAddr,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};
use tokio::io::{AsyncWriteExt, ReadHalf, WriteHalf};

pub type Tls = tokio_rustls::TlsStream<BoxIo>;

/// A device under the test's control, speaking the protocol by hand.
pub struct Raw {
    r: ReadHalf<Tls>,
    w: WriteHalf<Tls>,
}

pub fn key(lab: &Lab, i: usize) -> Identity {
    Identity::load_or_create(&lab.path(i).join("device.key")).unwrap()
}

impl Raw {
    pub fn new(io: Tls) -> Self {
        let (r, w) = tokio::io::split(io);
        Self { r, w }
    }
    /// Connects as a trusted device and says hello.
    pub async fn connect(host: &MemHost, me: &Identity, to: &Dev, bulk: bool) -> Self {
        let hello = wire::Hello {
            name: "raw".into(),
            session: 7,
            bulk,
            ..Default::default()
        };
        Self::greet(host, me, to, hello).await
    }
    pub async fn greet(host: &MemHost, me: &Identity, to: &Dev, hello: wire::Hello) -> Self {
        let addr: SocketAddr = format!("10.0.0.1:{PORT}").parse().unwrap();
        let io = host.dial(addr).await.unwrap();
        let mut raw = Self::new(connect_as(io, me, me, to.id).await.unwrap());
        assert!(matches!(raw.read().await.unwrap(), Msg::Hello(_)));
        raw.write(Msg::Hello(hello)).await;
        raw
    }
    pub async fn read(&mut self) -> io::Result<Msg> {
        loop {
            let f = wire::read_frame(&mut self.r, wire::MAX_FRAME).await?;
            if let Some(m) = wire::decode(f)? {
                return Ok(m);
            }
        }
    }
    pub async fn write(&mut self, m: Msg) {
        self.bytes(&wire::encode(m)).await;
    }
    pub async fn bytes(&mut self, b: &[u8]) {
        // The engine may have hung up already, which is what is being tested.
        let _ = self.w.write_all(b).await;
        let _ = self.w.flush().await;
    }
    pub async fn answers(&mut self) -> bool {
        self.write(Msg::Ping(wire::Ping {
            nonce: 99,
            clock_ms: 0,
            clip: None,
        }))
        .await;
        timeout(secs(1), async {
            loop {
                match self.read().await {
                    Ok(Msg::Pong(p)) if p.nonce == 99 => return true,
                    Ok(_) => {}
                    Err(_) => return false,
                }
            }
        })
        .await
        .unwrap_or(false)
    }
    pub async fn ack_for(&mut self, id: ClipId) -> wire::Ack {
        loop {
            if let Msg::Ack(a) = self.read().await.unwrap()
                && a.id == id.0
            {
                return a;
            }
        }
    }
}

/// A clip as a device would announce it.
pub fn clip_of(from: DeviceId, data: &ClipData, at: u64) -> (ClipMeta, wire::Clip) {
    let meta = ClipMeta {
        id: new_id(),
        origin: from,
        stamp: Stamp {
            ms: 1_900_000_000_000 + at,
            counter: 0,
        },
        hash: content_hash(data),
        parts: data
            .parts
            .iter()
            .map(|(f, b)| (*f, b.len() as u64))
            .collect(),
    };
    let c = meta.to_wire(0, None);
    (meta, c)
}

/// Two engines, and a third trusted device without one.
pub async fn with_raw() -> (Lab, Dev, Dev, Arc<MemHost>, Identity) {
    let lab = Lab::new(&["alpha", "beta", "raw"], false);
    let (a, b) = (lab.start(0).await, lab.start(1).await);
    meet(&[&a, &b]).await;
    let (host, me) = (lab.host(2), key(&lab, 2));
    (lab, a, b, host, me)
}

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
    // The last strike is counted just after its alert is read.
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

/// Holds back change events, as polling does.
struct Late {
    inner: FakeClipboard,
    hold: Arc<AtomicBool>,
    held: Arc<Mutex<Vec<clipsync_clipboard::Event>>>,
    sink: Arc<Mutex<Option<EventSink>>>,
}

impl Late {
    fn release(&self) {
        self.hold.store(false, Relaxed);
        let held = std::mem::take(&mut *self.held.lock().unwrap());
        let sink = self.sink.lock().unwrap();
        for e in held {
            sink.as_ref().unwrap()(e);
        }
    }
}

impl Clipboard for Late {
    fn subscribe(&self, sink: EventSink) {
        *self.sink.lock().unwrap() = Some(sink);
        let (hold, held, sink) = (self.hold.clone(), self.held.clone(), self.sink.clone());
        self.inner.subscribe(Box::new(move |e| {
            if hold.load(Relaxed) {
                held.lock().unwrap().push(e);
            } else {
                sink.lock().unwrap().as_ref().unwrap()(e);
            }
        }));
    }
    fn access(&self) -> Access {
        self.inner.access()
    }
    fn read(&self, at: Generation, want: &[Format], l: Limits) -> Result<ClipData, ReadError> {
        self.inner.read(at, want, l)
    }
    fn write(
        &self,
        clip: &ClipData,
        id: ClipId,
        expected: Generation,
    ) -> Result<WriteOutcome, WriteError> {
        self.inner.write(clip, id, expected)
    }
    fn set_activity(&self, a: Activity) {
        self.inner.set_activity(a);
    }
}

#[tokio::test(start_paused = true)]
async fn the_users_own_copy_beats_an_arriving_clip() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start(0).await;
    let (mut c, d) = lab.config(1, 0);
    let late = Arc::new(Late {
        inner: d.clip.clone(),
        hold: Arc::default(),
        held: Arc::default(),
        sink: Arc::default(),
    });
    c.clipboard = late.clone();
    let b = d.with(Engine::start(c).await.unwrap());
    meet(&[&a, &b]).await;
    b.copy("earlier");
    a.until_text("earlier", ms(50)).await;

    // B's user copies, and before B notices, a clip arrives from A.
    late.hold.store(true, Relaxed);
    b.copy("mine");
    a.copy("theirs");
    a.until_delivery(
        &b,
        Delivery::Refused {
            reason: RefusedBecause::Newer,
        },
        secs(1),
    )
    .await;
    assert_eq!((b.text(), b.arrivals()), ("mine".into(), 0));
    late.release();
    a.until_text("mine", ms(50)).await;
    assert_eq!(b.text(), "mine");
}

#[tokio::test(start_paused = true)]
async fn a_clipboard_that_cannot_be_written_is_reported() {
    let (_lab, a, b) = pair_up().await;
    b.clip.set_behaviour(Behaviour {
        write_fails: true,
        ..Default::default()
    });
    a.copy("x");
    a.until_delivery(
        &b,
        Delivery::Refused {
            reason: RefusedBecause::Failed,
        },
        secs(1),
    )
    .await;
}

/// Runs on the real clock, since a stuck read blocks a real thread.
#[tokio::test(flavor = "multi_thread")]
async fn a_stuck_read_blocks_nothing_else() {
    let lab = Lab::new(&["alpha", "beta", "gamma"], false);
    let mut d = Vec::new();
    for i in 0..3 {
        d.push(
            lab.start_with(i, 0, |c| {
                c.inline_clipboard = None;
                // A frozen engine would be noticed well within the 2 seconds.
                c.timings.ping_every = ms(100);
                c.timings.ping_timeout = ms(500);
                c.timings.overdue = ms(400);
            })
            .await,
        );
    }
    meet(&d.iter().collect::<Vec<_>>()).await;
    let (a, b, c) = (&d[0], &d[1], &d[2]);
    let mut events = a.engine.events();
    b.clip.set_behaviour(Behaviour {
        never_answers: true,
        ..Default::default()
    });
    b.copy("stuck");
    sleep(ms(50)).await;
    for i in 0..10 {
        let text = format!("meanwhile {i}");
        a.copy(&text);
        c.until_text(&text, ms(300)).await;
        sleep(ms(100)).await;
    }
    while let Ok(e) = events.try_recv() {
        assert!(
            !matches!(e, Event::DeviceState { .. }),
            "B seemed to be gone"
        );
    }
    let why = NoticeKind::NotSent {
        why: NotSent::AppDidNotAnswer,
    };
    b.until("a notice", secs(3), |v| {
        v.notices.iter().any(|n| n.kind == why)
    })
    .await;
    // The stuck copy was the user's latest here, so nothing replaced it.
    b.clip.set_behaviour(Behaviour::default());
    a.copy("and then");
    b.until_text("and then", secs(1)).await;
}

/// Runs on the real clock, like the one above.
#[tokio::test(flavor = "multi_thread")]
async fn a_pause_does_not_wait_for_a_stuck_read() {
    let lab = Lab::new(&["alpha"], false);
    let a = lab.start_with(0, 0, |c| c.inline_clipboard = None).await;
    a.clip.set_behaviour(Behaviour {
        never_answers: true,
        ..Default::default()
    });
    a.copy("stuck");
    sleep(ms(200)).await;
    a.send(Command::SetPaused { paused: true });
    let start = std::time::Instant::now();
    while !a.clip.is_paused() {
        assert!(start.elapsed() < secs(1), "it waited for the read");
        sleep(ms(5)).await;
    }
}

/// Runs on the real clock, because the clipboard manager is a real thread.
#[tokio::test(flavor = "multi_thread")]
async fn two_clipboard_managers_cannot_fight_for_ever() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let mut d = Vec::new();
    for i in 0..2 {
        d.push(lab.start_with(i, 0, |c| c.inline_clipboard = None).await);
        let rewrite: fn(&ClipData) -> ClipData =
            |c| ClipData::text(format!("{}!", c.as_text().unwrap_or_default()));
        d[i].clip.set_behaviour(Behaviour {
            rewrite: Some(rewrite),
            ..Default::default()
        });
    }
    meet(&d.iter().collect::<Vec<_>>()).await;
    d[0].copy("round");
    sleep(secs(1)).await;
    let count = || d[0].arrivals() + d[1].arrivals();
    let before = count();
    assert!(before < 12, "{before} writes");
    sleep(secs(1)).await;
    assert_eq!(count(), before, "still fighting");
    let looping = NoticeKind::NotSent {
        why: NotSent::RewriteLoop,
    };
    assert!(d.iter().any(|d| d.has_notice(|n| *n == looping)));
}

fn fuzz_for() -> Duration {
    let s = std::env::var("CLIPSYNC_FUZZ_SECS")
        .ok()
        .and_then(|s| s.parse().ok());
    secs(s.unwrap_or(3))
}

/// Correct messages of every kind, to damage.
fn samples(me: DeviceId) -> Vec<Vec<u8>> {
    let text = ClipData::text("some text to damage");
    let (_, mut small) = clip_of(me, &text, 1);
    small.inline = Some(Bytes::from_static(b"some text to damage"));
    let (_, big) = clip_of(me, &ClipData::png(png(400 << 10, 1)), 2);
    let member = wire::Member {
        id: vec![9; 32],
        name: "someone".into(),
        addrs: vec!["10.0.0.9:1".into()],
        // Never higher than a real one, so that B stays paired.
        epoch: 1,
        ..Default::default()
    };
    [
        Msg::Hello(wire::Hello {
            name: "raw".into(),
            session: 7,
            ..Default::default()
        }),
        Msg::Clip(small),
        Msg::Clip(big),
        Msg::Want(wire::Want { id: vec![1; 16] }),
        Msg::Want(wire::Want { id: Vec::new() }),
        Msg::Chunk(wire::Chunk {
            offset: 0,
            data: png(5000, 3),
        }),
        Msg::Ack(wire::Ack {
            id: vec![1; 16],
            kind: 1,
            ..Default::default()
        }),
        Msg::Ping(wire::Ping {
            nonce: 1,
            clock_ms: 2,
            clip: None,
        }),
        Msg::Pong(wire::Ping {
            nonce: 1,
            clock_ms: 2,
            clip: None,
        }),
        Msg::Members(wire::Members { list: vec![member] }),
        Msg::Status(wire::Status {
            paused: false,
            name: "raw".into(),
            addrs: Vec::new(),
        }),
        Msg::Goodbye(wire::Goodbye { reason: 3 }),
    ]
    .into_iter()
    .map(|m| wire::encode(m).to_vec())
    .collect()
}

fn damage(b: &mut Vec<u8>, next: &mut impl FnMut() -> u64) {
    for _ in 0..1 + next() % 4 {
        let at = next() as usize % b.len().max(1);
        match next() % 5 {
            0 => b[at] = next() as u8,
            1 => b[at] ^= 1 << (next() % 8),
            2 => b.truncate(at.max(1)),
            3 => b.insert(at, next() as u8),
            _ => {
                let more: Vec<_> = b[at..].iter().take(next() as usize % 64).copied().collect();
                b.splice(at..at, more);
            }
        }
    }
}

#[test]
fn fuzz_the_decoder() {
    let mut next = noise(seed());
    let good = samples(Identity::generate().id);
    let end = std::time::Instant::now() + fuzz_for();
    let mut n = 0u64;
    while std::time::Instant::now() < end {
        for _ in 0..1000 {
            let mut b = if next().is_multiple_of(4) {
                (0..1 + next() % 200).map(|_| next() as u8).collect()
            } else {
                good[next() as usize % good.len()][4..].to_vec()
            };
            damage(&mut b, &mut next);
            if let Ok(Some(Msg::Clip(c))) = wire::decode(b.into())
                && let Some(m) = ClipMeta::from_wire(&c)
            {
                assert!(m.parts.iter().all(|(_, n)| *n <= wire::CLIP_MAX));
                if let Some(all) = c.inline {
                    let _ = m.assemble(all);
                }
            }
            n += 1;
        }
    }
    println!("{n} frames");
}

#[tokio::test]
async fn fuzz_a_live_connection() {
    let mut next = noise(seed());
    let (_lab, a, b, host, me) = with_raw().await;
    let good = samples(me.id);
    let end = Instant::now() + fuzz_for();
    let (mut frames, mut connections) = (0u64, 0u64);
    while Instant::now() < end {
        connections += 1;
        let mut raw = Raw::connect(&host, &me, &a, next().is_multiple_of(2)).await;
        for _ in 0..1 + next() % 50 {
            let mut body = good[next() as usize % good.len()][4..].to_vec();
            if !next().is_multiple_of(3) {
                damage(&mut body, &mut next);
            }
            let mut frame = (body.len() as u32).to_be_bytes().to_vec();
            frame.extend(body);
            // Now and then the framing itself is damaged too.
            if next().is_multiple_of(20) {
                damage(&mut frame, &mut next);
            }
            raw.bytes(&frame).await;
            frames += 1;
        }
        // Reading lets the engine finish, and shows that it is still there.
        let _ = raw.answers().await;
        if connections % 50 == 0 {
            let text = format!("still working {connections}");
            // Fuzzed stamps may lie in the future, but a new copy beats them.
            a.copy(&text);
            b.until_text(&text, secs(5)).await;
            assert_eq!(a.sees(&b).state, DeviceState::Connected);
        }
    }
    println!("{frames} frames on {connections} connections");
    a.copy("the end");
    b.until_text("the end", secs(5)).await;
}

/// The clipboard runs other people's code. The first copy after it broke down
/// has to work, on the clipboard's own thread as well.
#[tokio::test(flavor = "multi_thread")]
async fn a_clipboard_that_panics_is_used_again() {
    for inline in [Some(Duration::ZERO), None] {
        let lab = Lab::new(&["alpha", "beta"], false);
        let mut d = Vec::new();
        for i in 0..2 {
            d.push(lab.start_with(i, 0, |c| c.inline_clipboard = inline).await);
        }
        let (a, b) = (&d[0], &d[1]);
        meet(&[a, b]).await;
        let broken = |v: &View| {
            v.notices
                .iter()
                .any(|n| n.kind == NoticeKind::ClipboardFailed)
        };
        let panics = || Behaviour {
            panics: true,
            ..Default::default()
        };
        // While reading,
        a.clip.set_behaviour(panics());
        a.copy("lost");
        a.until("a notice", secs(1), broken).await;
        a.copy("one");
        b.until_text("one", secs(1)).await;
        // and while writing.
        b.clip.set_behaviour(panics());
        a.copy("not written");
        b.until("a notice", secs(1), broken).await;
        a.until_delivery(
            b,
            Delivery::Refused {
                reason: RefusedBecause::Failed,
            },
            secs(1),
        )
        .await;
        a.copy("two");
        b.until_text("two", secs(1)).await;
    }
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
