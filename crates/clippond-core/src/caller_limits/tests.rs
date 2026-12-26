use super::*;
use std::net::Ipv4Addr;

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}
fn inside(all: &[Permit]) -> Vec<usize> {
    (0..all.len())
        .filter(|i| !all[*i].evicted.is_set())
        .collect()
}

#[tokio::test(start_paused = true)]
async fn each_address_has_a_few_places_and_the_newest_caller_gets_one() {
    let limits = CallerLimits::default();
    let one: Vec<_> = (0..7)
        .map(|_| limits.admit(ip("192.0.2.1")).unwrap())
        .collect();
    assert_eq!(inside(&one), [3, 4, 5, 6]);
    // A whole /64 of IPv6 is one address, and the next one is another.
    let many = |net| {
        let name = move |i| ip(&format!("2001:db8:0:{net}::{i}"));
        (1..7)
            .map(|i| limits.admit(name(i)).unwrap())
            .collect::<Vec<_>>()
    };
    let (a, b) = (many(1), many(2));
    assert_eq!(
        (inside(&a), inside(&b)),
        (vec![2, 3, 4, 5], vec![2, 3, 4, 5])
    );
    assert_eq!(inside(&one), [3, 4, 5, 6]);
}

#[tokio::test(start_paused = true)]
async fn strangers_cannot_crowd_out_devices_or_pairing() {
    let limits = CallerLimits::default();
    limits.device_seen(DeviceId([1; 32]), ip("10.0.0.1"));
    let friend = limits.admit(ip("10.0.0.1")).unwrap();
    let pairing = limits.admit(ip("10.0.0.2")).unwrap();
    pairing.wants_to_pair();
    let all: Vec<_> = (0..200)
        .map(|i| limits.admit(ip(&format!("192.0.2.{i}"))).unwrap())
        .collect();
    assert_eq!(inside(&all).len(), 32);
    assert!(!friend.evicted.is_set() && !pairing.evicted.is_set());
    // Nor can those who pair crowd out each other for more than a moment.
    let pairs: Vec<_> = (0..20)
        .map(|i| {
            let p = limits.admit(ip(&format!("198.51.100.{i}"))).unwrap();
            p.wants_to_pair();
            p
        })
        .collect();
    assert_eq!(inside(&pairs).len(), 8);
    assert!(!friend.evicted.is_set());
    drop((all, pairs, friend, pairing));
    assert!(lock(&limits.0).callers.is_empty());
}

/// A few addresses that call without a break always have the newest callers.
/// The one who called once is still not the one to go.
#[tokio::test(start_paused = true)]
async fn whoever_holds_the_most_places_makes_room() {
    let limits = CallerLimits::default();
    let enter = |net: &str, i: usize| limits.admit(ip(&format!("{net}.{}", i % 8))).unwrap();
    let mut crowd: Vec<_> = (0..100).map(|i| enter("192.0.2", i)).collect();
    let one = limits.admit(ip("203.0.113.1")).unwrap();
    crowd.extend((0..1000).map(|i| enter("192.0.2", i)));
    assert!(!one.evicted.is_set());
    // The same for places to pair.
    let pairing = limits.admit(ip("203.0.113.1")).unwrap();
    pairing.wants_to_pair();
    crowd.extend((0..1000).map(|i| {
        let p = enter("198.51.100", i % 2);
        p.wants_to_pair();
        p
    }));
    assert!(!pairing.evicted.is_set() && !one.evicted.is_set());
    // One place among the strangers is free, as whoever pairs leaves there.
    assert_eq!(inside(&crowd).len(), 30 + 7);
}

#[tokio::test(start_paused = true)]
async fn a_device_is_known_by_its_address_for_a_day() {
    let limits = CallerLimits::default();
    let hour = Duration::from_secs(3600);
    limits.device_seen(DeviceId([1; 32]), ip("10.0.0.1"));
    tokio::time::advance(23 * hour).await;
    assert_eq!(
        limits.admit(ip("10.0.0.1")).unwrap().from,
        Source::Paired(ip("10.0.0.1"))
    );
    tokio::time::advance(2 * hour).await;
    assert_eq!(
        limits.admit(ip("10.0.0.1")).unwrap().from,
        Source::Stranger(ip("10.0.0.1"))
    );
}

#[tokio::test(start_paused = true)]
async fn an_address_is_ignored_for_a_minute_unless_a_device_lives_there() {
    let limits = CallerLimits::default();
    let fails = |a: &str| limits.admit(ip(a)).map(|p| p.misbehaved()).is_some();
    let mut let_in = 0;
    for i in 0..40 {
        let_in += u32::from(fails(&format!("2001:db8::{i}")));
    }
    assert_eq!(let_in, MAX_FAILURES);
    tokio::time::advance(IGNORED_FOR).await;
    assert!(fails("2001:db8::1"));

    limits.device_seen(DeviceId([1; 32]), ip("10.0.0.1"));
    assert!((0..100).all(|_| fails("10.0.0.1")));
    // Not once it has been gone for long, or was removed.
    tokio::time::advance(DEVICE_ADDR_FOR).await;
    assert!(!(0..100).all(|_| fails("10.0.0.1")));
    limits.device_seen(DeviceId([1; 32]), ip("10.0.0.3"));
    limits.forget(&DeviceId([1; 32]));
    assert!(!(0..100).all(|_| fails("10.0.0.3")));
}

/// Many addresses that each fail once must not hide the one that fails all
/// the time, whether it began before them or after.
#[tokio::test(start_paused = true)]
async fn a_crowd_of_offenders_hides_nobody() {
    let limits = CallerLimits::default();
    let crowd = |from: u32| {
        for i in from..from + MAX_FAILING as u32 + 100 {
            limits
                .admit(Ipv4Addr::from((20 << 24) + i).into())
                .unwrap()
                .misbehaved();
        }
    };
    let fails = |a: &str| limits.admit(ip(a)).map(|p| p.misbehaved()).is_some();
    let before = (0..20).filter(|_| fails("10.0.0.1")).count();
    crowd(0);
    assert_eq!(
        before + (0..100).filter(|_| fails("10.0.0.1")).count(),
        MAX_FAILURES as usize
    );
    assert_eq!(
        (0..100).filter(|_| fails("10.0.0.2")).count(),
        MAX_FAILURES as usize
    );
    crowd(10_000);
    assert!(!fails("10.0.0.1") && !fails("10.0.0.2"));
    assert!(lock(&limits.0).failures.len() <= MAX_FAILING);
}

#[tokio::test(start_paused = true)]
async fn getting_in_clears_what_went_wrong_before() {
    let limits = CallerLimits::default();
    for _ in 0..5 {
        for _ in 0..MAX_FAILURES - 1 {
            limits.admit(ip("10.0.0.1")).unwrap().misbehaved();
        }
        limits.admit(ip("10.0.0.1")).unwrap().succeeded();
    }
}

#[tokio::test(start_paused = true)]
async fn a_device_that_moves_a_lot_does_not_fill_the_memory() {
    let limits = CallerLimits::default();
    for i in 0..100 {
        limits.device_seen(DeviceId([1; 32]), ip(&format!("10.0.0.{i}")));
    }
    let d = lock(&limits.0);
    assert_eq!(d.device_addrs[&DeviceId([1; 32])].len(), MAX_DEVICE_ADDRS);
    assert_eq!(d.source(ip("10.0.0.99")), Source::Paired(ip("10.0.0.99")));
    assert_eq!(d.source(ip("10.0.0.1")), Source::Stranger(ip("10.0.0.1")));
}
