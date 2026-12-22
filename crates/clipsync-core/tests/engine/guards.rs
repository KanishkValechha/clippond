//! Limits on what a stranger, a neighbour on the network or a paired device
//! that has turned bad can do to us.

use crate::{
    hostile::{Raw, clip_of, key, with_raw},
    *,
};
use clipsync_clipboard::fake::Behaviour;
use clipsync_core::{
    api::{Notice, PairingAttempt, RefusedBecause},
    identity::Identity,
    testing::connect_as,
    wire::{self, Msg},
};
use std::{collections::HashSet, net::SocketAddr};
use tokio::io::AsyncReadExt;

fn alpha() -> SocketAddr {
    format!("10.0.0.1:{PORT}").parse().unwrap()
}

/// The first of three parts of an image, said to be `more` bytes longer.
async fn begin(raw: &mut Raw, from: DeviceId, seed: u64, more: u64) -> Bytes {
    let image = png(300 << 10, seed);
    let (_, mut c) = clip_of(from, &ClipData::png(image.clone()), seed);
    c.parts[0].size += more;
    raw.write(Msg::Clip(c)).await;
    send_part(raw, &image, 0).await;
    image
}

async fn send_part(raw: &mut Raw, image: &Bytes, i: usize) {
    let at = i * wire::CHUNK;
    let data = image.slice(at..image.len().min(at + wire::CHUNK));
    raw.write(Msg::Chunk(wire::Chunk {
        offset: at as u64,
        data,
    }))
    .await;
}

/// Security item 1. Which ID is smaller used to decide who tidies up.
#[tokio::test(start_paused = true)]
async fn one_device_gets_few_connections_and_one_unfinished_clip() {
    let mut orders = HashSet::new();
    while orders.len() < 2 {
        let (_lab, a, _b, host, me) = with_raw().await;
        if !orders.insert(a.id < me.id) {
            continue;
        }
        for bulk in [false, true] {
            let mut all = Vec::new();
            for i in 0..12 {
                let mut raw = Raw::connect(&host, &me, &a, bulk).await;
                begin(&mut raw, me.id, i, 16 << 20).await;
                all.push(raw);
            }
            sleep(secs(1)).await;
            let mut open = Vec::new();
            for (i, raw) in all.iter_mut().enumerate() {
                if raw.answers().await {
                    open.push(i);
                }
            }
            // The newest ones, as the others may well be dead.
            assert!(open == [11] || open == [10, 11], "{open:?}, bulk {bulk}");
        }

        // Two connections, each with half a clip. Only the later one counts.
        let mut one = Raw::connect(&host, &me, &a, true).await;
        let x = begin(&mut one, me.id, 100, 0).await;
        let mut two = Raw::connect(&host, &me, &a, true).await;
        let y = begin(&mut two, me.id, 101, 0).await;
        sleep(ms(10)).await;
        for i in 1..3 {
            send_part(&mut one, &x, i).await;
        }
        sleep(secs(1)).await;
        assert_eq!(a.arrivals(), 0);
        for i in 1..3 {
            send_part(&mut two, &y, i).await;
        }
        sleep(secs(1)).await;
        assert_eq!(a.arrivals(), 1);
        assert_eq!(a.clip.contents(), ClipData::png(y));
    }
}

fn entry(id: DeviceId, name: &str, epoch: u64, removed: bool) -> wire::Member {
    let addrs = vec!["10.0.0.77:1".into()];
    wire::Member {
        id: id.0.to_vec(),
        name: name.into(),
        epoch,
        removed,
        addrs,
        ..Default::default()
    }
}

fn invented(n: u8) -> DeviceId {
    DeviceId([n; 32])
}

fn removals(v: &View) -> Vec<Notice> {
    let of = |n: &&Notice| matches!(n.kind, NoticeKind::DeviceRemoved { .. });
    v.notices.iter().filter(of).cloned().collect()
}
fn additions(v: &View) -> Vec<Notice> {
    let of = |n: &&Notice| matches!(n.kind, NoticeKind::DeviceAdded { .. });
    v.notices.iter().filter(of).cloned().collect()
}
fn counted(n: &[Notice]) -> u32 {
    n.iter().map(|n| 1 + n.others).sum()
}

/// Security items 2, 4 and 5.
#[tokio::test(start_paused = true)]
async fn what_a_bad_device_adds_and_removes_can_be_seen_and_undone() {
    let (lab, a, b, host, me) = with_raw().await;
    let mut raw = Raw::connect(&host, &me, &a, false).await;
    // It claims that the user removed beta, and buries that under 40 devices
    // it made up. The first of them pretends to be beta.
    let mut list = vec![entry(b.id, "", 2, true)];
    list.extend((1..=40).map(|n| {
        let name = if n == 1 {
            "Beta".into()
        } else {
            format!("made up {n}")
        };
        entry(invented(n), &name, 1, false)
    }));
    list.push(entry(invented(41), "gone", 1, false));
    raw.write(Msg::Members(wire::Members { list })).await;
    a.until("the removal", secs(1), |v| find(v, b.id).is_none())
        .await;
    for n in 0..200u8 {
        // Coming and going makes no more room, and pushes nothing out.
        let entry = entry(
            invented(1 + n % 40),
            "again",
            2 + u64::from(n / 40),
            n % 80 >= 40,
        );
        raw.write(Msg::Members(wire::Members { list: vec![entry] }))
            .await;
    }
    sleep(secs(1)).await;
    let v = a.view();
    let who = |n: &Notice| match &n.kind {
        NoticeKind::DeviceRemoved { name, by, .. } => (name.clone(), by.clone()),
        _ => unreachable!(),
    };
    assert_eq!(who(&removals(&v)[0]), ("beta".into(), Some("raw".into())));
    assert!(v.notices.len() <= 12, "{:#?}", v.notices);
    assert!(counted(&additions(&v)) >= 16);
    let brought: Vec<_> = v.devices.iter().filter(|d| d.id != me.id).collect();
    assert!((1..=16).contains(&brought.len()), "{}", brought.len());
    assert!(brought.iter().all(|d| d.introduced_by == Some(me.id)));
    assert_eq!(find(&v, me.id).unwrap().introduced_by, None);

    // It is remembered.
    a.send(Command::Shutdown);
    timeout(secs(2), a.engine.stopped()).await.unwrap();
    a.host.power_off();
    drop(raw);
    let a = lab.start(0).await;
    let v = a.view();
    assert_eq!(
        v.devices
            .iter()
            .filter(|d| d.introduced_by == Some(me.id))
            .count(),
        brought.len()
    );

    // Without `and_introduced` only that device goes.
    a.send(Command::RemoveDevice {
        device: invented(1),
        and_introduced: false,
    });
    let n = brought.len();
    let _ = a
        .until("one gone", secs(1), |v| find(v, invented(1)).is_none())
        .await;
    assert!(a.view().devices.len() >= n);
    // What the user is asked about is what goes.
    let v = a.view();
    let told: HashSet<_> = find(&v, me.id)
        .unwrap()
        .introduced
        .iter()
        .copied()
        .collect();
    let others: HashSet<_> = v
        .devices
        .iter()
        .map(|d| d.id)
        .filter(|id| *id != me.id)
        .collect();
    assert_eq!(told, others);
    a.send(Command::RemoveDevice {
        device: me.id,
        and_introduced: true,
    });
    a.until("all gone", secs(1), |v| v.devices.is_empty()).await;
    let v = a.view();
    assert!(removals(&v).iter().any(|n| who(n) == ("raw".into(), None)));
    assert!(v.notices.len() <= 8, "{:#?}", v.notices);
}

#[tokio::test(start_paused = true)]
async fn sixteen_devices_by_introduction_and_no_two_with_the_same_name() {
    let (_lab, a, b, host, me) = with_raw().await;
    let mut raw = Raw::connect(&host, &me, &a, false).await;
    let list = (1..=40)
        .map(|n| entry(invented(n), "beta", 1, false))
        .collect();
    raw.write(Msg::Members(wire::Members { list })).await;
    a.until("introductions", secs(1), |v| v.devices.len() > 2)
        .await;
    sleep(secs(1)).await;
    let v = a.view();
    assert_eq!(v.devices.len(), 2 + 16);
    let names: HashSet<_> = v.devices.iter().map(|d| d.name.clone()).collect();
    assert_eq!(names.len(), 2 + 16);
    assert_eq!(find(&v, b.id).unwrap().name, "beta");
    assert!(names.contains("beta (2)"));
    // They stay until dismissed, combined, and none goes uncounted.
    let new = additions(&v);
    assert_eq!((new.len(), counted(&new)), (4, 16));
    sleep(secs(3600)).await;
    assert_eq!(additions(&a.view()).len(), 4);
    for n in new {
        a.send(Command::DismissNotice { id: n.id });
    }
    a.until("none", secs(1), |v| v.notices.is_empty()).await;
    // A device can't take another's name later either.
    let status = wire::Status {
        paused: false,
        name: "beta (2)".into(),
        addrs: Vec::new(),
    };
    raw.write(Msg::Status(status)).await;
    sleep(secs(1)).await;
    let v = a.view();
    let names: HashSet<_> = v.devices.iter().map(|d| d.name.clone()).collect();
    assert_eq!(names.len(), 2 + 16);
    assert_eq!(find(&v, b.id).unwrap().name, "beta");
}

/// A device removes another, brings it back, and is removed itself, along with
/// all it introduced. What the user paired by hand is not among that.
#[tokio::test(start_paused = true)]
async fn a_bad_device_does_not_take_a_good_one_along() {
    let (_lab, a, b, host, me) = with_raw().await;
    let mut raw = Raw::connect(&host, &me, &a, false).await;
    for (epoch, removed) in [(1, true), (2, false), (2, true), (3, false)] {
        let list = vec![
            entry(b.id, "beta", epoch, removed),
            entry(invented(1), "x", 1, false),
        ];
        raw.write(Msg::Members(wire::Members { list })).await;
        assert!(raw.answers().await);
        assert_eq!(find(&a.view(), b.id).is_none(), removed);
    }
    assert_eq!(
        find(&a.view(), invented(1)).unwrap().introduced_by,
        Some(me.id)
    );
    a.send(Command::RemoveDevice {
        device: me.id,
        and_introduced: true,
    });
    sleep(secs(1)).await;
    let left: Vec<_> = a
        .view()
        .devices
        .iter()
        .map(|d| (d.id, d.introduced_by))
        .collect();
    assert_eq!(left, [(b.id, None)]);
}

/// Fails the way a device does that is not paired.
async fn knock(host: &MemHost, to: DeviceId) -> bool {
    let stranger = Identity::generate();
    let Ok(io) = host.dial(alpha()).await else {
        return false;
    };
    match connect_as(io, &stranger, &stranger, to).await {
        Ok(s) => Raw::new(s)
            .read()
            .await
            .unwrap_err()
            .to_string()
            .contains("AccessDenied"),
        Err(_) => false,
    }
}

/// Security item 3. Two honest devices were talked into dialling each other's
/// addresses with the wrong expectations until each ignored the other.
#[tokio::test(start_paused = true)]
async fn an_address_where_a_device_lives_is_never_ignored() {
    // Alpha doesn't know where beta is, so beta has to be let in.
    let lab = Lab::new(&["alpha", "beta"], false);
    let nowhere = addrs(&["10.0.0.99".into()], PORT);
    let (pa, pb) = (lab.path(0), lab.path(1));
    introduce(&[
        (&pa, "alpha", addrs(&lab.ips[0], PORT)),
        (&pb, "beta", nowhere.clone()),
    ])
    .unwrap();
    let a = lab.start(0).await;
    let b = lab.start_with(1, 0, |c| c.advertise = Some(nowhere)).await;
    meet(&[&a, &b]).await;
    for _ in 0..80 {
        assert!(knock(&b.host, a.id).await, "ignored");
    }
    lab.net.route("10.0.0.1", "10.0.0.2").cut();
    b.until_lost(&a, secs(1)).await;
    let took = b.until_state(&a, DeviceState::Connected, secs(20)).await;
    println!("back after {took:?}");
    assert!(took < secs(8));
    // Other addresses still are.
    let other = lab.net.host(&["10.0.0.200"]);
    let mut heard = 0;
    for _ in 0..80 {
        heard += u32::from(knock(&other, a.id).await);
    }
    assert!((30..=32).contains(&heard), "{heard}");
}

/// Security item 6.
#[tokio::test(start_paused = true)]
async fn silent_strangers_keep_nobody_out() {
    let lab = Lab::new(&["alpha", "beta", "gamma"], false);
    let nowhere = addrs(&["10.0.0.99".into()], PORT);
    let (pa, pb) = (lab.path(0), lab.path(1));
    introduce(&[
        (&pa, "alpha", addrs(&lab.ips[0], PORT)),
        (&pb, "beta", nowhere.clone()),
    ])
    .unwrap();
    std::fs::remove_file(lab.path(2).join("devices.json")).unwrap();
    lab.net.route("10.0.0.1", "10.0.0.2").set_delay(ms(5));
    let a = lab.start(0).await;
    let c = lab.start(2).await;
    // Everybody in the house dials and says nothing, over and over.
    let net = lab.net.clone();
    let crowd = tokio::spawn(async move {
        let hosts: Vec<_> = (10..110)
            .map(|i| net.host(&[&format!("10.0.1.{i}")]))
            .collect();
        let mut held = std::collections::VecDeque::new();
        loop {
            for h in &hosts {
                if let Ok(io) = h.dial(alpha()).await {
                    held.push_back(io);
                }
                if held.len() > 400 {
                    held.pop_front();
                }
                sleep(ms(5)).await;
            }
        }
    });
    sleep(secs(3)).await;
    // Beta comes for the first time, so its address means nothing yet.
    let b = lab.start_with(1, 0, |c| c.advertise = Some(nowhere)).await;
    let took = b.until_state(&a, DeviceState::Connected, secs(10)).await;
    println!("in after {took:?}");
    assert!(took < secs(1));
    lab.net.route("10.0.0.1", "10.0.0.2").cut();
    b.until_lost(&a, secs(1)).await;
    b.until_state(&a, DeviceState::Connected, secs(2)).await;
    // So does a device that wants to pair.
    a.send(Command::StartPairing);
    a.until("an offer", secs(1), |v| v.pairing.is_some()).await;
    let link = a.view().pairing.as_ref().unwrap().link.clone();
    // Over a VPN, so that it needs its place for longer than strangers get.
    lab.net.route("10.0.0.1", "10.0.0.3").set_delay(ms(60));
    c.send(Command::PairWithLink { link });
    c.until("pairing", secs(5), |v| {
        matches!(v.attempt, Some(PairingAttempt::Paired { .. }))
    })
    .await;
    crowd.abort();
}

#[tokio::test(start_paused = true)]
async fn whoever_says_nothing_is_shown_out_after_five_seconds() {
    let (lab, a, ..) = with_raw().await;
    let other = lab.net.host(&["10.0.0.200"]);
    let mut io = other.dial(alpha()).await.unwrap();
    let start = Instant::now();
    let got = timeout(secs(60), io.read(&mut [0; 16]))
        .await
        .expect("it hangs up");
    assert!(matches!(got, Ok(0) | Err(_)));
    let took = start.elapsed();
    assert!((secs(4)..=secs(6)).contains(&took), "{took:?}");
    // With a certificate and no greeting it is the same.
    let io = other.dial(alpha()).await.unwrap();
    let raw_key = key(&lab, 2);
    let mut raw = Raw::new(connect_as(io, &raw_key, &raw_key, a.id).await.unwrap());
    let start = Instant::now();
    while raw.read().await.is_ok() {}
    let took = start.elapsed();
    assert!((secs(4)..=secs(6)).contains(&took), "{took:?}");
}

/// Security item 8, as far as it can be seen from outside.
#[tokio::test(start_paused = true)]
async fn discovery_can_be_lied_to_without_much_harm() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let nowhere = addrs(&["10.0.0.99".into()], PORT);
    let (pa, pb) = (lab.path(0), lab.path(1));
    introduce(&[(&pa, "alpha", nowhere.clone()), (&pb, "beta", nowhere)]).unwrap();
    let a = lab.start(0).await;
    let minute = async || {
        let before = a.host.dials();
        sleep(secs(60)).await;
        a.host.dials() - before
    };
    sleep(secs(120)).await;
    let usual = minute().await;
    let many: Vec<_> = (0..2000)
        .map(|i| format!("10.7.{}.{}", i / 250, 1 + i % 250))
        .collect();
    a.engine.discovered("id-of-beta", addrs(&many, PORT));
    let lied_to = minute().await;
    println!("{usual} dials a minute, then {lied_to}");
    assert!(
        lied_to > usual && lied_to <= 10 * (usual + 6),
        "{usual} {lied_to}"
    );
    // It is forgotten unless somebody says it again.
    sleep(secs(600)).await;
    assert!(minute().await <= usual + 1);
    // However many strangers are announced, a paired device is not pushed out.
    a.engine
        .discovered("id-of-beta", addrs(&["10.0.0.2".into()], PORT));
    for i in 0..10_000 {
        a.engine
            .discovered(&format!("stranger {i}"), addrs(&["10.0.0.55".into()], PORT));
    }
    let b = lab.start(1).await;
    a.until_state(&b, DeviceState::Connected, secs(12)).await;
}

/// An address nobody has, and a different one each time.
fn lie(n: usize) -> Vec<PathAddr> {
    addrs(&[format!("10.7.{}.{}", n / 250 % 250, 1 + n % 250)], PORT)
}

#[tokio::test(start_paused = true)]
async fn lies_about_a_device_cause_few_dials() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start(0).await;
    // Until it only looks every ten seconds.
    sleep(secs(60)).await;
    // It refuses at once, whatever the port.
    let _busy = lab.net.host(&["10.0.0.50"]);
    // Beta's computer is on, and Clip Sync isn't running there.
    let _beta = lab.host(1);
    let refused = |n: usize| addrs(&["10.0.0.50".into()], 1 + n as u16 % 60_000);
    for (what, lie) in [
        ("silent", &lie as &dyn Fn(usize) -> _),
        ("refused", &refused),
    ] {
        for rate in [190, 1600] {
            let (before, start) = (a.host.dials(), Instant::now());
            for n in 0..rate * 60 {
                if start.elapsed() >= secs(60) {
                    break;
                }
                a.engine.discovered("id-of-beta", lie(n));
                sleep(secs(1) / rate as u32).await;
            }
            let dials = a.host.dials() - before;
            println!("{rate} lies a second, {what}: {dials} dials in a minute");
            // One a second, and the usual ones with the saved address and the lie.
            assert!(dials <= 80, "{dials}");
        }
    }
}

/// Both are lied to all the time, on networks where it takes long to connect.
#[tokio::test(start_paused = true)]
async fn lies_do_not_keep_two_devices_apart() {
    for (rtt, saved) in [90, 120, 200]
        .into_iter()
        .flat_map(|r| [(r, true), (r, false)])
    {
        let lab = Lab::new(&["alpha", "beta"], false);
        lab.net.route("10.0.0.1", "10.0.0.2").set_delay(ms(rtt / 2));
        if !saved {
            let nowhere = addrs(&["10.0.0.99".into()], PORT);
            let (pa, pb) = (lab.path(0), lab.path(1));
            introduce(&[(&pa, "alpha", nowhere.clone()), (&pb, "beta", nowhere)]).unwrap();
        }
        let (a, b) = (lab.start(0).await, lab.start(1).await);
        let truth = |i: u8| addrs(&[format!("10.0.0.{i}")], PORT);
        let start = Instant::now();
        let mut n = 0;
        while a.sees(&b).state != DeviceState::Connected && start.elapsed() < secs(60) {
            // The truth is heard beside the lies, as each comes from another
            // sender.
            let with = |i| {
                if saved {
                    lie(n)
                } else {
                    [truth(i), lie(n)].concat()
                }
            };
            a.engine.discovered("id-of-beta", with(2));
            b.engine.discovered("id-of-alpha", with(1));
            n += 1;
            sleep(ms(20)).await;
        }
        let took = start.elapsed();
        println!("round trip {rtt} ms, address saved: {saved}, connected after {took:?}");
        assert!(took < secs(1), "{took:?}");
    }
}

/// Security item 10. Whoever guesses gets this many goes for each time the user
/// opens the pairing screen, however long it stays open.
#[tokio::test(start_paused = true)]
async fn an_open_pairing_screen_does_not_give_guesses_for_ever() {
    let lab = Lab::new(&["alpha", "guesser"], false);
    std::fs::remove_file(lab.path(0).join("devices.json")).unwrap();
    std::fs::remove_file(lab.path(1).join("devices.json")).unwrap();
    let (a, b) = (lab.start(0).await, lab.start(1).await);
    a.send(Command::StartPairing);
    let mut guesses = 0;
    for _ in 0..40 {
        sleep(secs(1)).await;
        // Two at a time, so that the code is never cancelled for three.
        for _ in 0..2 {
            let Some(code) = a.view().pairing.as_ref().unwrap().code.clone() else {
                break;
            };
            let wrong = if code == "000000" { "000001" } else { "000000" };
            b.send(Command::CancelPairing);
            b.until("a clean slate", secs(1), |v| v.attempt.is_none())
                .await;
            let target = format!("10.0.0.1:{PORT}");
            b.send(Command::PairWithCode {
                target,
                code: wrong.into(),
            });
            b.until("a result", secs(20), |v| {
                matches!(v.attempt, Some(PairingAttempt::Failed { .. }))
            })
            .await;
            guesses += 1;
        }
        sleep(secs(121)).await;
    }
    println!("{guesses} guesses");
    assert!((8..=12).contains(&guesses), "{guesses}");
    // The user can always start again.
    a.send(Command::StartPairing);
    a.until("a code", secs(1), |v| {
        v.pairing.as_ref().is_some_and(|p| p.code.is_some())
    })
    .await;
}

/// The device list is on the disk once. Saying another name every second used
/// to write it every time.
#[tokio::test(start_paused = true)]
async fn a_name_that_keeps_changing_is_rarely_saved() {
    let (lab, a, _b, host, me) = with_raw().await;
    let mut raw = Raw::connect(&host, &me, &a, false).await;
    let read = || std::fs::read(lab.path(0).join("devices.json")).unwrap();
    let (mut last, mut writes) = (read(), 0);
    for i in 0..300 {
        let status = wire::Status {
            paused: false,
            name: format!("raw {i}"),
            addrs: Vec::new(),
        };
        raw.write(Msg::Status(status)).await;
        sleep(secs(1)).await;
        assert!(raw.answers().await);
        let now = read();
        writes += u32::from(now != last);
        last = now;
    }
    println!("{writes} writes in five minutes");
    assert!((1..=7).contains(&writes), "{writes}");
    // The last one does get there.
    sleep(secs(65)).await;
    assert!(String::from_utf8(read()).unwrap().contains("raw 299"));
}

#[tokio::test(start_paused = true)]
async fn a_peer_that_never_reads_costs_little_memory() {
    let (_lab, a, _b, host, me) = with_raw().await;
    // It greets and then leaves everything unread.
    let raw = Raw::connect(&host, &me, &a, false).await;
    a.until_state_of(me.id, DeviceState::Connected, secs(1))
        .await;
    let text = "x".repeat(200 << 10);
    let start = Instant::now();
    for i in 0..60 {
        a.copy(&format!("{i} {text}"));
    }
    // 12 MB wait for it. It is cut off at once, not when a ping times out.
    a.until("giving up", ms(100), |v| {
        find(v, me.id).is_some_and(|d| d.state != DeviceState::Connected)
    })
    .await;
    assert!(start.elapsed() < ms(200));
    drop(raw);
}

/// A network that comes and goes cuts handshakes short. From outside that looks
/// like somebody giving up, which hurts nobody.
#[tokio::test(start_paused = true)]
async fn hanging_up_halfway_is_no_offence() {
    let (lab, a, _b, _host, me) = with_raw().await;
    // Nobody has been at this address before.
    let host = lab.net.host(&["10.0.0.200"]);
    lab.net.route("10.0.0.1", "10.0.0.200").set_delay(ms(20));
    for i in 0..90u64 {
        let io = host.dial(alpha()).await.unwrap();
        // Before the first byte, halfway, and just before the end.
        let wait = [0, 30, 70][i as usize % 3];
        let _ = timeout(ms(wait), async {
            let s = connect_as(io, &me, &me, a.id).await;
            sleep(secs(1)).await;
            drop(s);
        })
        .await;
        sleep(ms(50)).await;
    }
    let mut raw = Raw::connect(&host, &me, &a, false).await;
    assert!(raw.answers().await);
}

/// A clip that is waiting for the clipboard when its device is removed.
#[tokio::test(flavor = "multi_thread")]
async fn a_removed_device_writes_nothing_more() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start(0).await;
    let b = lab.start_with(1, 0, |c| c.inline_clipboard = None).await;
    meet(&[&a, &b]).await;
    let delay = ms(400);
    b.clip.set_behaviour(Behaviour {
        write_delay: delay,
        ..Default::default()
    });
    a.copy("being written");
    a.until_delivery(&b, Delivery::Received, secs(1)).await;
    sleep(ms(50)).await;
    a.copy("waiting");
    sleep(ms(50)).await;
    a.until_delivery(&b, Delivery::Received, secs(1)).await;
    b.send(Command::RemoveDevice {
        device: a.id,
        and_introduced: false,
    });
    b.until("the removal", ms(200), |v| v.devices.is_empty())
        .await;
    sleep(delay * 3).await;
    // What had begun can't be stopped.
    assert_eq!((b.text(), b.arrivals()), ("being written".into(), 1));
}

/// The same for a pause.
#[tokio::test(flavor = "multi_thread")]
async fn a_paused_device_writes_nothing_more() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start(0).await;
    let b = lab.start_with(1, 0, |c| c.inline_clipboard = None).await;
    meet(&[&a, &b]).await;
    b.clip.set_behaviour(Behaviour {
        write_delay: ms(400),
        ..Default::default()
    });
    a.copy("being written");
    a.until_delivery(&b, Delivery::Received, secs(1)).await;
    sleep(ms(50)).await;
    a.copy("waiting");
    sleep(ms(50)).await;
    a.until_delivery(&b, Delivery::Received, secs(1)).await;
    b.send(Command::SetPaused { paused: true });
    let refused = Delivery::Refused {
        reason: RefusedBecause::Paused,
    };
    a.until_delivery(&b, refused, secs(2)).await;
    sleep(ms(1200)).await;
    assert_eq!((b.text(), b.arrivals()), ("being written".into(), 1));
    b.send(Command::SetPaused { paused: false });
    b.until_text("waiting", secs(2)).await;
}

/// An image is being checked on another thread as its sender is removed, or as
/// the user pauses. It must not even count as the current clip.
#[tokio::test(start_paused = true)]
async fn what_is_still_being_checked_can_be_turned_away() {
    let mut hit = [0; 2];
    for i in 0..16u64 {
        let (_lab, a, b) = pair_up().await;
        b.copy("mine");
        a.until_text("mine", secs(1)).await;
        a.clip.user_copy(ClipData::png(png(8 << 20, i)));
        // Up to the moment that everything has arrived.
        while b.arrivals() == 0
            && !matches!(a.delivery(&b), Some(Delivery::Sending { sent, .. }) if sent >= 7 << 20)
        {
            tokio::task::yield_now().await;
        }
        let which = i as usize % 2;
        b.send(match which {
            0 => Command::RemoveDevice {
                device: a.id,
                and_introduced: false,
            },
            _ => Command::SetPaused { paused: true },
        });
        b.until("that", secs(1), |v| v.devices.is_empty() || v.paused)
            .await;
        if b.arrivals() > 0 {
            continue;
        }
        hit[which] += 1;
        sleep(secs(1)).await;
        assert_eq!((b.arrivals(), b.text()), (0, "mine".into()));
        assert_eq!(b.view().last.as_ref().map(|l| l.from), Some(None));
    }
    println!("in time {hit:?} of 8 each");
    assert!(hit.iter().all(|n| *n > 2), "{hit:?}");
}

/// The other side takes the start of a large clip and then says nothing more on
/// that connection. The other one is fine.
#[tokio::test(start_paused = true)]
async fn a_transfer_that_stands_still_is_given_up() {
    async fn answer_until(raw: &mut Raw, f: impl Fn(&Msg) -> bool) {
        loop {
            match raw.read().await.unwrap() {
                Msg::Ping(p) => raw.write(Msg::Pong(p)).await,
                m if f(&m) => return,
                _ => {}
            }
        }
    }
    let (_lab, a, _b, host, me) = with_raw().await;
    let mut control = Raw::connect(&host, &me, &a, false).await;
    let mut bulk = Raw::connect(&host, &me, &a, true).await;
    let fine = tokio::spawn(async move { answer_until(&mut control, |_| false).await });
    a.clip.user_copy(ClipData::png(png(8 << 20, 1)));
    answer_until(&mut bulk, |m| matches!(m, Msg::Chunk(_))).await;
    let start = Instant::now();
    while bulk.read().await.is_ok() {}
    let took = start.elapsed();
    println!("given up after {took:?}");
    // A slow line may need seconds for each part.
    assert!((secs(4)..secs(6)).contains(&took), "{took:?}");
    assert_eq!(
        find(&a.view(), me.id).unwrap().state,
        DeviceState::Connected
    );
    fine.abort();
}
