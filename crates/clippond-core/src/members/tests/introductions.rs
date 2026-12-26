use super::*;

#[test]
fn only_the_user_ends_what_the_user_paired() {
    let (a, bad, x) = (dev(1), dev(8), dev(9));
    let away_and_back = |m: &mut Members, epoch| {
        m.merge(a, bad, &list(vec![entry(x, epoch, true)]));
        assert!(m.get(&x).is_none());
        m.merge(a, bad, &list(vec![entry(x, epoch + 1, false)]));
        assert!(m.get(&x).is_some());
    };
    let mut ma = Members::default();
    ma.pair(bad, &info("Bad"));
    ma.pair(x, &info("X"));
    away_and_back(&mut ma, 1);
    assert_eq!((ma.root_of(&x), ma.introduced_through(&bad)), (x, vec![]));
    // Also after it has been saved.
    let saved = serde_json::to_vec(&ma).unwrap();
    ma = serde_json::from_slice(&saved).unwrap();
    away_and_back(&mut ma, 2);
    assert_eq!(ma.introduced_through(&bad), vec![]);
    // Once the user has removed it here, it is there on the other's word.
    ma.remove(&x);
    ma.merge(a, bad, &list(vec![entry(x, 4, false)]));
    assert_eq!(ma.introduced_through(&bad), vec![x]);
    away_and_back(&mut ma, 4);
    assert_eq!(ma.introduced_through(&bad), vec![x]);
    // And until they pair it by hand again.
    ma.pair(x, &info("X"));
    away_and_back(&mut ma, 5);
    assert_eq!(ma.introduced_through(&bad), vec![]);
}

#[test]
fn introductions_are_counted_by_the_device_paired_by_hand() {
    let (a, b, x) = (dev(1), dev(2), dev(9));
    let mut ma = Members::default();
    ma.pair(b, &info("B"));
    ma.pair(x, &info("X"));
    let some = |from: usize, n| {
        list(
            (from..from + n)
                .map(|n| entry(stranger(n), 1, false))
                .collect::<Vec<_>>(),
        )
    };
    // X brings ten, one of those brings the rest, and that is all of them.
    assert_eq!(ma.merge(a, x, &some(0, 10)).len(), 10);
    assert_eq!(ma.merge(a, stranger(3), &some(100, 40)).len(), 6);
    assert_eq!(ma.merge(a, x, &some(200, 40)).len(), 0);
    assert_eq!(ma.merge(a, stranger(100), &some(200, 40)).len(), 0);
    // B's are its own affair.
    assert_eq!(ma.merge(a, b, &some(300, 1)).len(), 1);
    assert_eq!(ma.list[&stranger(3)].introduced_by, Some(x));
    assert_eq!(ma.list[&stranger(100)].introduced_by, Some(stranger(3)));
    assert_eq!(ma.root_of(&stranger(100)), x);

    // Its word that B brought them counts for nothing, as it can't say so.
    // Naming a device that is here changes nothing about it either.
    ma.merge(
        a,
        x,
        &list(vec![entry(b, 5, false), entry(stranger(300), 5, false)]),
    );
    assert_eq!(ma.list[&b].introduced_by, None);
    assert_eq!(ma.list[&stranger(300)].introduced_by, Some(b));

    // Going through one that has been removed still leads to X.
    ma.remove(&stranger(3));
    let through = ma.introduced_through(&x);
    assert_eq!(through.len(), 15);
    assert!(!through.contains(&b) && !through.contains(&stranger(300)));
    // Pairing one by hand makes it the user's own.
    ma.pair(stranger(100), &info("mine"));
    assert_eq!(ma.introduced_through(&x).len(), 14);

    // Survives being saved, and older files can still be read.
    let saved = serde_json::to_string(&ma).unwrap();
    let read: Members = serde_json::from_str(&saved).unwrap();
    assert_eq!(read.list, ma.list);
}

#[test]
fn devices_that_brought_each_other_back_still_count_for_the_first() {
    let (a, b, x, y) = (dev(1), dev(2), dev(8), dev(9));
    let mut ma = Members::default();
    ma.pair(b, &info("B"));
    ma.merge(a, b, &list(vec![entry(x, 1, false)]));
    ma.merge(a, x, &list(vec![entry(y, 1, false)]));
    ma.merge(a, b, &list(vec![entry(x, 1, true)]));
    ma.merge(a, y, &list(vec![entry(x, 2, false)]));
    assert_eq!(ma.list[&x].introduced_by, Some(y));
    assert_eq!((ma.root_of(&x), ma.root_of(&y)), (b, b));
    assert_eq!(
        (ma.introduced_through(&x), ma.introduced_through(&y)),
        (vec![y], vec![x])
    );
    assert_eq!(ma.introduced_through(&b), [x, y]);
}

/// Whose word a device is here on must not depend on records that come and
/// go. Compared with a memory that never forgets, while devices are paired,
/// removed, brought back by others and pushed out of the records.
#[test]
fn who_brought_a_device_is_never_forgotten() {
    let (seed, mut next) = noise();
    for story in 0..100 {
        let me = dev(0);
        let mut m = Members::default();
        // Everyone behind each device that is here, nearest first.
        let mut behind = BTreeMap::<DeviceId, Vec<DeviceId>>::new();
        let mut by_hand = BTreeSet::new();
        let mut floods = 0;
        for step in 0..80 {
            let x = dev(1 + next(13) as u8);
            let here: Vec<_> = behind.keys().copied().collect();
            let from = here.get(next(here.len().max(1))).copied();
            let epoch = m.list.get(&x).map_or(0, |r| r.epoch) + 1;
            match (next(12), from) {
                (0, _) | (_, None) => {
                    assert!(m.pair(x, &info("x")));
                    behind.insert(x, Vec::new());
                    by_hand.insert(x);
                }
                (1, _) => {
                    if m.remove(&x) {
                        by_hand.remove(&x);
                    }
                    behind.remove(&x);
                }
                (2, Some(from)) => {
                    for i in m.introduced_through(&from) {
                        m.remove(&i);
                        by_hand.remove(&i);
                    }
                    behind.retain(|_, b| !b.contains(&from));
                    assert_eq!(m.active().count(), behind.len());
                }
                // Pushes out every record that a list can.
                (3, Some(from)) => {
                    let mut full = false;
                    while !full {
                        full = m.removed().count() == MAX_REMOVED;
                        floods += 1;
                        let ids = (0..16).map(|n| stranger(floods * 100 + n));
                        let mut all: Vec<_> = ids.map(|i| entry(i, 900, false)).collect();
                        m.merge(me, from, &list(all.clone()));
                        all.iter_mut().for_each(|w| w.removed = true);
                        m.merge(me, from, &list(all));
                    }
                }
                (4..=6, Some(from)) if x != from => {
                    m.merge(me, from, &list(vec![entry(x, epoch, true)]));
                    behind.remove(&x);
                }
                (_, Some(from)) if x != from => {
                    let new = m.get(&x).is_none();
                    m.merge(me, from, &list(vec![entry(x, epoch, false)]));
                    if new && by_hand.contains(&x) {
                        behind.insert(x, Vec::new());
                    } else if new {
                        let mut b = vec![from];
                        b.extend(behind[&from].iter().filter(|i| **i != x));
                        behind.insert(x, b);
                    }
                }
                _ => {}
            }
            let at = format!("seed {seed}, story {story}, step {step}");
            let here: Vec<_> = m.active().map(|(i, _)| i).collect();
            assert_eq!(here, behind.keys().copied().collect::<Vec<_>>(), "{at}");
            for n in 1..=13 {
                let x = dev(n);
                let through = behind
                    .iter()
                    .filter(|(_, b)| b.contains(&x))
                    .map(|(i, _)| *i);
                assert_eq!(
                    m.introduced_through(&x),
                    through.collect::<Vec<_>>(),
                    "{at}"
                );
                if let Some(b) = behind.get(&x) {
                    assert_eq!(m.root_of(&x), *b.last().unwrap_or(&x), "{at}");
                }
            }
        }
    }
}

/// One device brings another and is removed by it, over and over. Records of
/// the dead must neither pile up nor hide who began it.
#[test]
fn a_long_line_of_introductions_stays_short_and_counts_for_its_first() {
    let (a, x) = (dev(1), dev(9));
    let mut ma = Members::default();
    ma.pair(x, &info("X"));
    let mut from = x;
    for n in 0..1000 {
        assert_eq!(
            ma.merge(a, from, &list(vec![entry(stranger(n), 1, false)]))
                .len(),
            1
        );
        if n > 0 {
            ma.merge(a, x, &list(vec![entry(stranger(n - 1), 1, true)]));
        }
        from = stranger(n);
        assert_eq!(
            (ma.root_of(&from), ma.introduced_through(&x)),
            (x, vec![from])
        );
    }
    assert!(serde_json::to_vec(&ma).unwrap().len() < 150_000);
    // All of them count as X's, which has fifteen places left.
    let many = (2000..2040).map(|n| entry(stranger(n), 1, false)).collect();
    assert_eq!(ma.merge(a, from, &list(many)).len(), MAX_INTRODUCED - 1);
    // Even when the first itself has gone.
    ma.remove(&x);
    for n in 3000..3100 {
        ma.remove(&stranger(2000));
        ma.merge(a, from, &list(vec![entry(stranger(n), 1, false)]));
        ma.remove(&from);
        from = stranger(n);
        assert_eq!(ma.root_of(&from), x);
    }
}
