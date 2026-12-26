use super::*;

#[test]
fn a_full_list_takes_no_more_and_still_hears_removals() {
    let (a, b) = (dev(1), dev(2));
    let mut ma = Members::default();
    // One device can't fill it, so there are four.
    let four = [b, dev(6), dev(7), dev(8)];
    for (n, id) in four.into_iter().enumerate() {
        ma.pair(id, &info(&format!("B{n}")));
    }
    let many = list((0..200).map(|n| entry(stranger(n), 1, false)).collect());
    let added = four.map(|from| ma.merge(a, from, &many).len());
    assert_eq!(added, [16, 16, 16, MAX_DEVICES - 4 - 48]);
    assert_eq!(ma.active().count(), MAX_DEVICES);
    // By hand too, without touching anything.
    let before = (ma.my_epoch, ma.list.clone());
    assert!(!ma.has_room(&dev(5)));
    assert!(!ma.pair(
        dev(5),
        &wire::PairInfo {
            your_epoch: 7,
            ..info("E")
        }
    ));
    assert_eq!((ma.my_epoch, &ma.list), (before.0, &before.1));
    // One it has can be paired again.
    assert!(ma.pair(b, &info("B")));

    // A removal in the same list makes room, whatever the order.
    let swap = list(vec![entry(dev(5), 1, false), entry(stranger(0), 1, true)]);
    assert_eq!(ma.merge(a, b, &swap).len(), 2);
    assert!(ma.get(&dev(5)).is_some() && ma.get(&stranger(0)).is_none());
    // Bringing back a removed one needs room as well.
    assert_eq!(
        ma.merge(a, b, &list(vec![entry(stranger(0), 2, false)])),
        vec![]
    );
    assert_eq!(ma.active().count(), MAX_DEVICES);
}

#[test]
fn removal_records_are_bounded_and_never_hide_a_removal() {
    let (a, b, c, d) = (dev(1), dev(2), dev(3), dev(4));
    let mut ma = Members::default();
    for x in [b, c, d] {
        ma.pair(x, &info("mine"));
    }
    ma.remove(&d);
    // Two devices that lists brought and took away, before and after.
    let (e, f) = (dev(6), dev(5));
    ma.merge(a, b, &list(vec![entry(e, 1, false), entry(f, 1, false)]));
    ma.merge(a, b, &list(vec![entry(e, 1, true)]));
    // B floods it, a list at a time.
    for round in 0..5 {
        let ids = (0..300).map(|n| stranger(round * 1000 + n));
        ma.merge(a, b, &list(ids.map(|x| entry(x, 900, true)).collect()));
    }
    assert_eq!(ma.removed().count(), MAX_REMOVED);
    assert!(
        ma.list.contains_key(&e),
        "unknown devices pushed out a real removal"
    );
    // Devices that were held are recorded even so.
    ma.merge(a, b, &list(vec![entry(f, 1, true)]));
    assert!(ma.list[&f].removed, "a removal was forgotten at once");
    for round in 0..20 {
        let ids: Vec<_> = (0..16)
            .map(|n| stranger(90_000 + round * 100 + n))
            .collect();
        let all = |removed| list(ids.iter().map(|x| entry(*x, 900, removed)).collect());
        assert_eq!(ma.merge(a, b, &all(false)).len(), 16);
        assert_eq!(ma.merge(a, b, &all(true)).len(), 16);
        assert_eq!(ma.removed().count(), MAX_REMOVED);
    }
    assert!(ma.list[&d].removed, "the user's own removal was forgotten");
    assert_eq!(ma.merge(a, b, &list(vec![entry(c, 1, true)])).len(), 1);
    assert!(ma.list[&c].removed);
    assert_eq!(ma.removed().count(), MAX_REMOVED);

    // Someone who still has C hears of it, though it is one of hundreds.
    let mut mb = Members::default();
    mb.pair(a, &info("A"));
    mb.pair(DeviceId([0xff; 32]), &info("last"));
    ma.pair(DeviceId([0xff; 32]), &info("last"));
    ma.remove(&DeviceId([0xff; 32]));
    let heard = mb.merge(b, a, &ma.to_wire());
    assert!(heard.contains(&Change::Removed(DeviceId([0xff; 32]), "last".into())));
}

#[test]
fn the_largest_list_fits_in_a_frame_and_is_read_to_the_end() {
    let (a, b) = (dev(1), dev(2));
    let long = |c: char| c.to_string().repeat(200);
    let addr = "vpn:[ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff%4294967295]:65535";
    let mut ma = Members::default();
    for n in 0..MAX_DEVICES + MAX_REMOVED {
        let big = wire::PairInfo {
            name: long('\u{1f600}'),
            platform: long('\u{1f600}'),
            addrs: vec![addr.into(); 40],
            discovery_id: long('\u{1f600}'),
            your_epoch: 1,
        };
        assert!(ma.pair(stranger(n), &big));
        assert_eq!(ma.get(&stranger(n)).unwrap().addrs.len(), MAX_ADDRS);
        if n < MAX_REMOVED {
            ma.remove(&stranger(n));
        }
    }
    let frame = wire::encode(wire::Msg::Members(ma.to_wire()));
    assert!(frame.len() <= wire::MAX_FRAME, "{}", frame.len());
    let Ok(Some(wire::Msg::Members(read))) = wire::decode(frame.freeze().split_off(4)) else {
        panic!("a full list must be readable")
    };
    let mut mb = Members::default();
    mb.pair(a, &info("A"));
    assert_eq!(read.list.len(), MAX_DEVICES + MAX_REMOVED);
    // The devices come last in it, after every record of a removal.
    assert_eq!(mb.merge(b, a, &read).len(), MAX_INTRODUCED);
    assert_eq!(mb.removed().count(), MAX_REMOVED);
}

#[test]
fn no_two_devices_look_the_same() {
    let (a, b, x) = (dev(1), dev(2), dev(9));
    let mut ma = Members::default();
    ma.pair(b, &info("Beta"));
    ma.pair(x, &info("x"));
    let mut e = entry(dev(5), 1, false);
    e.name = " be ta".into();
    let out = ma.merge(a, x, &list(vec![e]));
    assert_eq!(out, vec![Change::Added(dev(5), "be ta (2)".into())]);
    ma.pair(dev(6), &info("BETA"));
    // Renaming takes nobody's place, whatever it picks.
    for (name, shown) in [
        ("beta", "beta (4)"),
        ("Beta (3)", "Beta (3) (2)"),
        ("y", "y"),
        ("beta", "beta (4)"),
    ] {
        ma.rename(&x, name);
        assert_eq!(ma.get(&x).unwrap().shown(), shown);
    }
    let shown = [b, dev(5), dev(6)].map(|d| ma.get(&d).unwrap().shown());
    assert_eq!(shown, ["Beta", "be ta (2)", "BETA (3)"]);
    // Others hear the real name and work out their own.
    assert!(ma.to_wire().list.iter().all(|m| !m.name.contains('(')));
    // One that is alone with its name again keeps what people got used to.
    ma.remove(&b);
    ma.rename(&dev(6), "BETA");
    assert_eq!(ma.get(&dev(6)).unwrap().shown(), "BETA (3)");
    ma.pair(b, &info("Beta"));
    assert_eq!(ma.get(&b).unwrap().shown(), "Beta");
}

#[test]
fn hostile_details_are_cut_to_size() {
    let (a, b, c) = (dev(1), dev(2), dev(3));
    let mut ma = Members::default();
    ma.pair(b, &info("B"));
    let mut e = entry(c, 1, false);
    e.name = "\u{200b}\n".into();
    e.platform = "p".repeat(1000);
    e.discovery_id = "d".repeat(1000);
    e.addrs = vec!["nonsense".into(); 10];
    e.addrs.extend(vec!["10.0.0.1:1".to_string(); 90]);
    let mut short = entry(c, 1, false);
    short.id.pop();
    let out = ma.merge(a, b, &list(vec![short, e]));
    assert_eq!(out, vec![Change::Added(c, "Unnamed device".into())]);
    let m = ma.get(&c).unwrap();
    assert_eq!(
        (m.platform.len(), m.discovery_id.len(), m.addrs.len()),
        (60, 64, 6)
    );
}
