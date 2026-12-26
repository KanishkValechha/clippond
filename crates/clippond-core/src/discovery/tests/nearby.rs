use super::*;

#[tokio::test]
async fn a_crowd_fills_no_memory_and_pushes_out_no_friend() {
    let (_dir, engine, mut d) = lab().await;
    let start = Instant::now();
    d.pretend(start);
    let mut n = 0;
    let mut gets = |d: &mut Discovery, a: &Advert, ttl, from: u8| {
        n += 1;
        let at = start + Duration::from_millis(60) * n;
        d.gets(a, ttl, [10, 0, 0, from], at);
        at
    };
    gets(&mut d, &advert("id-of-beta"), TTL, 2);
    gets(&mut d, &advert("good"), TTL, 3);
    // One sender with many names keeps to its own share.
    for i in 0..100 {
        gets(&mut d, &advert(&format!("x{i}")), TTL, 66);
    }
    assert_eq!(d.known.len(), MAX_FROM_ONE + 2);
    // So do five together, and more of them lose their own lies first.
    for i in 0..500 {
        gets(&mut d, &advert(&format!("y{i}")), TTL, 67 + i as u8 % 5);
    }
    assert_eq!(d.known.len(), MAX_STRANGERS + 1);
    assert_eq!((d.addrs("id-of-beta").len(), d.addrs("good").len()), (1, 1));

    // From elsewhere, from an ordinary program, or as if from us.
    let at = start + Duration::from_secs(50);
    d.gets(&advert("outside"), TTL, [10, 9, 9, 9], at);
    let program = SocketAddr::from(([10, 0, 0, 5], 60_000));
    d.on_packet(0, &advert("program").packet(TTL).unwrap(), program, at);
    let copy = advert(&d.me);
    d.gets(&copy, TTL, LIAR, at);
    let me = d.me.clone();
    assert!(
        ["outside", "program", &me]
            .iter()
            .all(|i| d.addrs(i).is_empty())
    );

    // The list leaves out those who are paired already.
    let core = lab::core(&engine);
    engine.send(Command::SetPaused { paused: true });
    d.publish_nearby(at + PUBLISH_EVERY);
    let mut view = engine.view();
    let full = |v: &Arc<crate::api::View>| v.paused && v.nearby.len() == MAX_STRANGERS;
    let v = view.wait_for(full).await.unwrap().clone();
    assert!(v.nearby.iter().all(|n| n.key != "nearby/id-of-beta"));
    assert!(
        core.addrs_of(&v.devices[0].id)
            .contains(&"10.0.0.2:4321".parse().unwrap())
    );

    // They go when their time is up.
    d.on_time(at + NEARBY_FOR);
    assert!(d.known.values().all(|k| k.shown.is_none()) && d.known.len() == MAX_STRANGERS + 1);
    view.wait_for(|v| v.nearby.is_empty()).await.unwrap();
    d.on_time(at + ADDRS_FOR);
    assert!(d.known.is_empty());
    let addrs = core.addrs_of(&v.devices[0].id);
    assert!(addrs.iter().all(|a| a.addr.port() != 4321), "{addrs:?}");
}

#[tokio::test]
async fn nobody_speaks_for_another_sender() {
    let (_dir, engine, mut d) = lab().await;
    let mut now = Instant::now();
    d.pretend(now);
    d.second_socket(iface(2, 7), now);
    let real = advert_at("id-of-beta", [10, 0, 0, 2]);
    d.gets(&real, TTL, [10, 0, 0, 2], now);
    // The same ID with another address, and a goodbye in its name.
    d.gets(&advert_at("id-of-beta", LIAR), TTL, LIAR, now);
    assert_eq!(d.addrs("id-of-beta"), ["10.0.0.2:4321", "10.0.0.66:4321"]);
    d.gets(&real, 0, LIAR, now);
    assert_eq!(d.addrs("id-of-beta"), ["10.0.0.2:4321"]);
    // The engine hears the same.
    let core = lab::core(&engine);
    let beta = engine.view().borrow().devices[0].id;
    assert_eq!(core.found_of(&beta).len(), 1);
    // A real goodbye works.
    d.gets(&real, 0, [10, 0, 0, 2], now);
    assert!(d.addrs("id-of-beta").is_empty() && core.found_of(&beta).is_empty());

    // A crowd of liars on one network can't hide it on another.
    d.gets(
        &advert_at("id-of-beta", [10, 0, 7, 2]),
        TTL,
        [10, 0, 7, 2],
        now,
    );
    for i in 100..120 {
        now += Duration::from_millis(100);
        d.gets(
            &advert_at("id-of-beta", [10, 0, 0, i]),
            TTL,
            [10, 0, 0, i],
            now,
        );
    }
    let all = d.addrs("id-of-beta");
    assert!(
        all.len() == MAX_SENDERS && all.contains(&"10.0.7.2:4321".into()),
        "{all:?}"
    );
    assert_eq!(core.found_of(&beta).len(), MAX_SENDERS);

    // A liar who takes a stranger's ID and then uses up its share.
    d.gets(
        &advert_at("stranger", [10, 0, 0, 3]),
        TTL,
        [10, 0, 0, 3],
        now,
    );
    d.gets(&advert_at("stranger", LIAR), TTL, LIAR, now);
    for i in 0..3 * MAX_FROM_ONE {
        now += Duration::from_millis(100);
        d.gets(&advert(&format!("lie{i}")), TTL, LIAR, now);
    }
    assert_eq!(d.addrs("stranger"), ["10.0.0.3:4321"]);
}

#[tokio::test]
async fn the_nearby_list_changes_twice_a_second_at_most() {
    let (_dir, _engine, mut d) = lab().await;
    let start = Instant::now();
    d.pretend(start);
    let mut changes = HashSet::new();
    for i in 0..200 {
        let now = start + Duration::from_millis(20) * i;
        let name = format!("name {i}");
        let a = Advert {
            shown: Some((name, String::new())),
            ..advert("changing")
        };
        d.gets(&a, TTL, [10, 0, 0, 2 + i as u8 % 100], now);
        changes.insert(d.published_at.unwrap());
    }
    println!("{} changes in four seconds", changes.len());
    assert!((7..=9).contains(&changes.len()), "{}", changes.len());
    // The last one isn't lost.
    assert!(d.unpublished);
    d.on_time(d.published_at.unwrap() + PUBLISH_EVERY);
    assert!(!d.unpublished);
}

/// After a change of network, whoever does not answer is gone soon.
#[tokio::test]
async fn what_was_heard_before_a_change_has_to_be_confirmed() {
    let (_dir, _engine, mut d) = lab().await;
    let now = Instant::now();
    d.pretend(now);
    let from = [10, 0, 0, 2];
    for id in ["left", "still-here"] {
        d.gets(&advert(id), TTL, from, now);
    }
    // Trying again after an error is no reason to forget anybody.
    d.backoff.retry_at = Some(now);
    d.on_time(now);
    assert!(d.known.values().all(|k| k.until == now + ADDRS_FOR));
    d.pretend(now + SECOND);
    assert_eq!(d.known.len(), 2);
    d.gets(&advert("still-here"), TTL, from, now + 2 * SECOND);
    d.on_time(now + SECOND + CONFIRM);
    assert_eq!(
        d.known.keys().map(|s| &*s.id).collect::<Vec<_>>(),
        ["still-here"]
    );
}

/// Whoever copies the ID of a device in the list is heard after it, and may
/// well answer faster.
#[tokio::test(start_paused = true)]
async fn a_code_is_tried_with_the_sender_heard_first() {
    const TRUE: [u8; 4] = [10, 0, 0, 2];
    const GONE: [u8; 4] = [10, 0, 0, 9];
    for (senders, slow) in [([TRUE, LIAR], true), ([GONE, TRUE], false)] {
        let net = MemNet::default();
        let (_dir, engine, _) = lab::alpha(&net).await;
        let (_dir, host, _) = lab::alpha_with(&net, |c| c.net = net.host(&["10.0.0.2"])).await;
        let (_dir, liar, _) = lab::alpha_with(&net, |c| c.net = net.host(&["10.0.0.66"])).await;
        if slow {
            net.route("10.0.0.1", "10.0.0.2")
                .set_delay(Duration::from_millis(50));
        }
        let mut code = String::new();
        for e in [&liar, &host] {
            e.send(Command::StartPairing);
            let mut view = e.view();
            let v = view.wait_for(|v| v.pairing.is_some()).await.unwrap();
            code = v.pairing.as_ref().unwrap().code.clone().unwrap();
        }

        let mut d = Discovery::new(lab::core(&engine), Mdns::LoopbackOnly, 0);
        let mut now = Instant::now();
        d.pretend(now);
        for from in senders {
            d.gets(
                &Advert {
                    port: 1,
                    ..advert_at("copied", from)
                },
                TTL,
                from,
                now,
            );
            now += PUBLISH_EVERY;
        }
        d.on_time(now);
        let target = format!("{KEY_PREFIX}copied");
        engine.send(Command::PairWithCode { target, code });
        let mut view = engine.view();
        let done = |a: &PairingAttempt| *a != PairingAttempt::Connecting;
        let v = view
            .wait_for(|v| v.attempt.as_ref().is_some_and(done))
            .await
            .unwrap();
        let to = match v.attempt.as_ref().unwrap() {
            PairingAttempt::Paired { device, .. } => device,
            other => panic!("{other:?} with {senders:?}"),
        };
        assert_eq!(*to, lab::core(&host).me);
    }
}

#[tokio::test]
async fn no_two_names_on_the_screen_look_the_same() {
    let (_dir, engine, mut d) = lab().await;
    let now = Instant::now();
    d.pretend(now);
    // Beta is paired. The IDs sort the other way round.
    for (i, name) in ["Beta", "Study", "study", "ＯK"].into_iter().enumerate() {
        let a = Advert {
            shown: Some((name.into(), String::new())),
            ..advert(&format!("n{}", 9 - i))
        };
        d.gets(
            &a,
            TTL,
            [10, 0, 0, 10 + i as u8],
            now + Duration::from_millis(i as u64),
        );
    }
    d.publish_nearby(now + SECOND);
    let mut view = engine.view();
    let v = view.wait_for(|v| v.nearby.len() == 4).await.unwrap();
    let names: Vec<_> = v.nearby.iter().map(|n| &*n.name).collect();
    assert_eq!(names, ["Beta (2)", "Study", "study (2)", "ＯK"]);
    assert_eq!(v.devices[0].name, "beta");
}
