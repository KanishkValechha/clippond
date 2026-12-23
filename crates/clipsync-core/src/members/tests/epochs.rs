use super::*;

/// Threads that keep pairing and removing their own devices. Whatever one of
/// them does must not bring back what another has just removed.
#[test]
fn only_paired_devices_are_ever_trusted() {
    let trust = Arc::new(Trust::default());
    let roster = Roster::new(Members::default(), trust.clone());
    std::thread::scope(|s| {
        for n in 1..=4 {
            let (roster, trust) = (&roster, &trust);
            s.spawn(move || {
                for _ in 0..5000 {
                    roster.change(|m| m.pair(dev(n), &info("x")));
                    assert!(trust.contains(&dev(n)));
                    roster.change(|m| m.remove(&dev(n)));
                    assert!(!trust.contains(&dev(n)));
                }
            });
        }
    });
}

#[test]
fn removal_beats_introduction_and_repairing_beats_removal() {
    let (a, b, c) = (dev(1), dev(2), dev(3));
    let mut ma = Members {
        my_epoch: 1,
        ..Default::default()
    };
    let mut mb = Members {
        my_epoch: 1,
        ..Default::default()
    };
    ma.pair(b, &info("B"));
    ma.pair(c, &info("C"));
    mb.pair(a, &info("A"));
    assert_eq!(
        mb.merge(b, a, &ma.to_wire()),
        vec![Change::Added(c, "C".into())]
    );
    assert!(ma.remove(&c));
    // B has not heard yet and introduces C again.
    assert!(ma.merge(a, b, &mb.to_wire()).is_empty());
    assert!(ma.get(&c).is_none());
    assert_eq!(
        mb.merge(b, a, &ma.to_wire()),
        vec![Change::Removed(c, "C".into())]
    );
    // The user pairs C again on purpose.
    assert_eq!(ma.next_epoch(&c), 2);
    ma.pair(c, &info("C"));
    assert_eq!(
        mb.merge(b, a, &ma.to_wire()),
        vec![Change::Added(c, "C".into())]
    );
}

#[test]
fn a_removed_device_learns_it_and_can_return() {
    let (a, c) = (dev(1), dev(3));
    let mut ma = Members {
        my_epoch: 1,
        ..Default::default()
    };
    let mut mc = Members {
        my_epoch: 1,
        ..Default::default()
    };
    ma.pair(c, &info("C"));
    ma.remove(&c);
    assert_eq!(mc.merge(c, a, &ma.to_wire()), vec![Change::IWasRemoved]);
    let mut i = info("A");
    i.your_epoch = ma.next_epoch(&c);
    mc.pair(a, &i);
    ma.pair(c, &info("C"));
    assert!(mc.merge(c, a, &ma.to_wire()).is_empty());
}

#[test]
fn a_removed_device_cannot_bring_itself_back() {
    let (a, b, x) = (dev(1), dev(2), dev(9));
    let mut mb = Members::default();
    mb.pair(a, &info("A"));
    mb.pair(x, &info("X"));
    // A has removed X, and B has not heard yet.
    assert_eq!(mb.merge(b, x, &list(vec![entry(x, 2, false)])), vec![]);
    assert_eq!(mb.merge(b, x, &list(vec![entry(x, 2, true)])), vec![]);
    assert_eq!(mb.get(&x).unwrap().epoch, 1);
    let gone = mb.merge(b, a, &list(vec![entry(x, 1, true)]));
    assert_eq!(gone, vec![Change::Removed(x, "X".into())]);
    // The same words from anyone else are an introduction.
    assert_eq!(mb.merge(b, a, &list(vec![entry(x, 2, false)])).len(), 1);
}

#[test]
fn absurd_epochs_change_nothing_that_lasts() {
    let (a, b, c, x) = (dev(1), dev(2), dev(3), dev(9));
    let (mut ma, mut mc) = (Members::default(), Members::default());
    pair_up(a, &mut ma, c, &mut mc);
    ma.pair(x, &info("X"));
    for epoch in [MAX_STEP + 1, u64::MAX] {
        // Known, unknown, and removed.
        let all = [c, b].map(|d| entry(d, epoch, false)).to_vec();
        assert_eq!(ma.merge(a, x, &list(all)), vec![]);
    }
    assert_eq!((ma.get(&c).unwrap().epoch, ma.get(&b)), (1, None));
    // The largest epoch a list can give is allowed, and can be beaten.
    assert_eq!(
        ma.merge(a, x, &list(vec![entry(b, MAX_STEP, false)])).len(),
        1
    );
    let out = ma.merge(
        a,
        x,
        &list(vec![entry(c, u64::MAX, true), entry(b, u64::MAX, true)]),
    );
    assert_eq!(out.len(), 2, "a removal always works");
    assert_eq!(
        ma.merge(a, x, &list(vec![entry(c, u64::MAX, true)])),
        vec![]
    );
    assert_eq!(ma.next_epoch(&c), MAX_STEP + 1);
    pair_up(a, &mut ma, c, &mut mc);
    assert_eq!(
        ma.merge(a, x, &list(vec![entry(c, MAX_STEP, true)])),
        vec![]
    );
    assert_eq!(
        (ma.get(&c).unwrap().epoch, mc.my_epoch),
        (MAX_STEP + 1, MAX_STEP + 1)
    );

    // An honest removal at that height is obeyed too.
    let mut later = ma.clone();
    assert_eq!(
        later
            .merge(a, x, &list(vec![entry(c, MAX_STEP + 1, true)]))
            .len(),
        1
    );
    assert_eq!(later.next_epoch(&c), MAX_STEP + 2);

    // The same through a pairing by hand.
    for (theirs, mine) in [
        (MAX_STEP + 1, MAX_STEP + 1),
        (MAX_STEP + 2, 1),
        (u64::MAX, 1),
    ] {
        let mut m = Members::default();
        assert!(m.pair(
            x,
            &wire::PairInfo {
                your_epoch: theirs,
                ..info("X")
            }
        ));
        assert_eq!((m.my_epoch, m.get(&x).unwrap().epoch), (mine, 1));
    }
    // Even a damaged file can't make it overflow.
    ma.list.get_mut(&c).unwrap().epoch = u64::MAX;
    ma.remove(&c);
    assert!(ma.pair(c, &info("C")));
}

#[test]
fn what_the_peer_says_our_epoch_is_silences_old_removals() {
    let (a, c, d) = (dev(1), dev(3), dev(4));
    let (mut ma, mut mc) = (Members::default(), Members::default());
    pair_up(a, &mut ma, c, &mut mc);
    ma.remove(&c);
    pair_up(a, &mut ma, c, &mut mc);
    assert_eq!((mc.my_epoch, ma.get(&c).unwrap().epoch), (2, 2));
    mc.pair(d, &info("D"));
    // D still has the old removal.
    assert_eq!(mc.merge(c, d, &list(vec![entry(c, 1, true)])), vec![]);
    assert_eq!(mc.active().count(), 2);
    let now = list(vec![entry(a, 5, true), entry(c, 2, true)]);
    assert_eq!(mc.merge(c, d, &now), vec![Change::IWasRemoved]);
    assert_eq!(mc.merge(c, d, &list(vec![entry(c, 9, false)])), vec![]);
}

/// Whatever a paired device has said, removing it and pairing by hand must
/// put everything right.
#[test]
fn honest_devices_recover_from_anything_a_paired_one_says() {
    let ids = [dev(1), dev(2), dev(3)];
    let x = dev(9);
    let hears = |m: &mut Members, me, from, theirs: &wire::Members| {
        // As the engine does.
        if m.get(&from).is_some() && m.merge(me, from, theirs) == [Change::IWasRemoved] {
            m.list.retain(|_, d| d.removed);
        }
    };
    let gossip = |m: &mut [Members; 3]| {
        for _ in 0..3 {
            for (i, j) in [(0, 1), (1, 0), (0, 2), (2, 0), (1, 2), (2, 1)] {
                if m[i].get(&ids[j]).is_some() && m[j].get(&ids[i]).is_some() {
                    let says = m[i].to_wire();
                    hears(&mut m[j], ids[j], ids[i], &says);
                }
            }
        }
    };
    let hand = |m: &mut [Members; 3], i: usize, j: usize| {
        let (left, right) = m.split_at_mut(j);
        pair_up(ids[i], &mut left[i], ids[j], &mut right[0]);
    };
    let mut seed = 1u64;
    let mut next = |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    const EPOCHS: [u64; 10] = [0, 1, 2, 3, 999, 1000, 1001, 2001, u64::MAX - 1, u64::MAX];
    for _ in 0..1000 {
        let mut m = [(); 3].map(|()| Members::default());
        for (i, j) in [(0, 1), (0, 2), (1, 2)] {
            hand(&mut m, i, j);
        }
        for m in &mut m {
            let e = EPOCHS[next(10)];
            m.pair(
                x,
                &wire::PairInfo {
                    your_epoch: e,
                    ..info("X")
                },
            );
        }
        for _ in 0..next(12) {
            let who = [ids[0], ids[1], ids[2], x, dev(20), dev(21)];
            let says = (0..1 + next(4))
                .map(|_| entry(who[next(6)], EPOCHS[next(10)], next(2) == 0))
                .collect();
            let to = next(3);
            hears(&mut m[to], ids[to], x, &list(says));
            if next(3) == 0 {
                gossip(&mut m);
            }
        }
        // X may have had the first device drop everyone, itself included, so
        // the user removes it wherever it turns up. Once has to be enough.
        // A lie another device has yet to pass on can undo a pairing, so
        // the user may have to pair two devices again, but only once.
        let mut gone = m[0].remove(&x);
        for (i, j) in [(0, 1), (0, 2), (1, 2)].repeat(2) {
            if m[i].get(&ids[j]).is_none() || m[j].get(&ids[i]).is_none() {
                hand(&mut m, i, j);
            }
            gossip(&mut m);
            let seen = m[0].remove(&x);
            assert!(!(gone && seen), "X came back after being removed");
            gone |= seen;
            gossip(&mut m);
        }
        for (i, m) in m.iter().enumerate() {
            assert!(m.get(&x).is_none(), "X is back");
            let others = ids.iter().filter(|id| **id != ids[i]);
            assert!(
                others.clone().all(|id| m.get(id).is_some()),
                "{i} lost one: {m:?}"
            );
        }
    }
}
