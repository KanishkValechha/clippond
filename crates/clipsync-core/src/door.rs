//! Who may take up our time before proving who they are.
//!
//! Places are limited for each address and in total. When there are too many
//! callers, one from the address with the most of them makes room, or a few that
//! call without a break would push out one that calls once. Among those it is the
//! one who came first, because a device needs milliseconds for what a stranger
//! may drag out for seconds. So nobody can keep a paired device out by holding
//! places.

use crate::{identity::DeviceId, link::Latch, lock};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv6Addr},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::Instant;

/// Failures from one address before it is ignored, all within this long of the
/// first. It is then ignored for as long again.
const STRIKES: u32 = 30;
const STRIKES_FOR: Duration = Duration::from_secs(60);
const MAX_STRUCK: usize = 4096;
/// How long an address stays known as a paired device's.
const FRIEND_FOR: Duration = Duration::from_secs(24 * 3600);
/// Known addresses for one device.
const MAX_HOMES: usize = 8;

/// Where a caller comes from, as far as limits go.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Source {
    /// A paired device was here lately. Others may be behind the same address,
    /// but it is never ignored.
    Friend(IpAddr),
    /// One customer usually has a whole /64 of IPv6 addresses.
    Stranger(IpAddr),
}

/// Pairing has places of its own, so neither kind can crowd out the other.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Room {
    Friends,
    Strangers,
    Pairing,
}

impl Room {
    /// Places for each address, and in total.
    fn places(self) -> (usize, usize) {
        match self {
            Self::Friends => (8, 64),
            Self::Strangers => (4, 32),
            Self::Pairing => (4, 8),
        }
    }
}

struct Guest {
    number: u64,
    from: Source,
    room: Room,
    out: Arc<Latch>,
}

struct Strikes {
    count: u32,
    since: Instant,
}

#[derive(Default)]
struct Inside {
    /// The longest here come first.
    guests: Vec<Guest>,
    next: u64,
    homes: HashMap<DeviceId, Vec<(IpAddr, Instant)>>,
    strikes: HashMap<Source, Strikes>,
}

#[derive(Default)]
pub(crate) struct Door(Arc<Mutex<Inside>>);

/// Held during a handshake.
pub(crate) struct Place {
    door: Arc<Mutex<Inside>>,
    number: u64,
    from: Source,
    /// Set when somebody else needs the place.
    pub out: Arc<Latch>,
}

impl Inside {
    fn source(&self, ip: IpAddr) -> Source {
        let known = |(a, t): &(IpAddr, Instant)| *a == ip && t.elapsed() < FRIEND_FOR;
        if self.homes.values().flatten().any(known) {
            return Source::Friend(ip);
        }
        Source::Stranger(match ip {
            IpAddr::V6(a) => Ipv6Addr::from(u128::from(a) & !u128::from(u64::MAX)).into(),
            v4 => v4,
        })
    }

    /// Shows somebody out if there is one too many since `from` came.
    fn make_room(&mut self, room: Room, from: Source) {
        let (each, all) = room.places();
        let mut held = HashMap::<Source, usize>::new();
        for g in self.guests.iter().filter(|g| g.room == room) {
            *held.entry(g.from).or_default() += 1;
        }
        if held[&from] <= each && held.values().sum::<usize>() <= all {
            return;
        }
        let most = held.values().max().expect("somebody just came");
        let greedy = |g: &Guest| g.room == room && held[&g.from] == *most;
        let first = self.guests.iter().position(greedy).expect("just counted");
        self.guests.remove(first).out.set();
    }
}

impl Door {
    /// None if the address has misbehaved.
    pub fn enter(&self, ip: IpAddr) -> Option<Place> {
        let mut d = lock(&self.0);
        let from = d.source(ip);
        let bad = |s: &Strikes| s.count >= STRIKES && s.since.elapsed() < STRIKES_FOR;
        if d.strikes.get(&from).is_some_and(bad) {
            return None;
        }
        let room = match from {
            Source::Friend(_) => Room::Friends,
            Source::Stranger(_) => Room::Strangers,
        };
        let (number, out) = (d.next, Arc::new(Latch::new()));
        d.next += 1;
        d.guests.push(Guest {
            number,
            from,
            room,
            out: out.clone(),
        });
        d.make_room(room, from);
        Some(Place {
            door: self.0.clone(),
            number,
            from,
            out,
        })
    }

    /// A paired device has proved itself at this address.
    pub fn seen(&self, id: DeviceId, ip: IpAddr) {
        let mut d = lock(&self.0);
        let homes = d.homes.entry(id).or_default();
        homes.retain(|(a, _)| *a != ip);
        if homes.len() >= MAX_HOMES {
            homes.remove(0);
        }
        homes.push((ip, Instant::now()));
    }

    pub fn forget(&self, id: &DeviceId) {
        lock(&self.0).homes.remove(id);
    }
}

impl Place {
    /// The caller wants to pair.
    pub fn pairing(&self) {
        let mut d = lock(&self.door);
        if let Some(g) = d.guests.iter_mut().find(|g| g.number == self.number) {
            g.room = Room::Pairing;
            d.make_room(Room::Pairing, self.from);
        }
    }

    pub fn succeeded(&self) {
        lock(&self.door).strikes.remove(&self.from);
    }

    pub fn misbehaved(&self) {
        if matches!(self.from, Source::Friend(_)) {
            return;
        }
        let mut d = lock(&self.door);
        let all = &mut d.strikes;
        if all.len() >= MAX_STRUCK && !all.contains_key(&self.from) {
            all.retain(|_, s| s.since.elapsed() < STRIKES_FOR);
        }
        if all.len() >= MAX_STRUCK && !all.contains_key(&self.from) {
            // Whoever has done the least. Many that fail once must not hide the
            // one that fails all the time.
            let least = all
                .iter()
                .min_by_key(|(_, s)| (s.count, s.since))
                .map(|(a, _)| *a);
            all.remove(&least.expect("it is full"));
        }
        let new = || Strikes {
            count: 0,
            since: Instant::now(),
        };
        let s = all.entry(self.from).or_insert_with(new);
        if s.since.elapsed() >= STRIKES_FOR {
            *s = new();
        }
        s.count += 1;
        if s.count == STRIKES {
            // The minute of silence starts now.
            s.since = Instant::now();
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        lock(&self.door).guests.retain(|g| g.number != self.number);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }
    fn inside(all: &[Place]) -> Vec<usize> {
        (0..all.len()).filter(|i| !all[*i].out.is_set()).collect()
    }

    #[tokio::test(start_paused = true)]
    async fn each_address_has_a_few_places_and_the_newest_caller_gets_one() {
        let door = Door::default();
        let one: Vec<_> = (0..7)
            .map(|_| door.enter(ip("192.0.2.1")).unwrap())
            .collect();
        assert_eq!(inside(&one), [3, 4, 5, 6]);
        // A whole /64 of IPv6 is one address, and the next one is another.
        let many = |net| {
            let name = move |i| ip(&format!("2001:db8:0:{net}::{i}"));
            (1..7)
                .map(|i| door.enter(name(i)).unwrap())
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
        let door = Door::default();
        door.seen(DeviceId([1; 32]), ip("10.0.0.1"));
        let friend = door.enter(ip("10.0.0.1")).unwrap();
        let pairing = door.enter(ip("10.0.0.2")).unwrap();
        pairing.pairing();
        let all: Vec<_> = (0..200)
            .map(|i| door.enter(ip(&format!("192.0.2.{i}"))).unwrap())
            .collect();
        assert_eq!(inside(&all).len(), 32);
        assert!(!friend.out.is_set() && !pairing.out.is_set());
        // Nor can those who pair crowd out each other for more than a moment.
        let pairs: Vec<_> = (0..20)
            .map(|i| {
                let p = door.enter(ip(&format!("198.51.100.{i}"))).unwrap();
                p.pairing();
                p
            })
            .collect();
        assert_eq!(inside(&pairs).len(), 8);
        assert!(!friend.out.is_set());
        drop((all, pairs, friend, pairing));
        assert!(lock(&door.0).guests.is_empty());
    }

    /// A few addresses that call without a break always have the newest callers.
    /// The one who called once is still not the one to go.
    #[tokio::test(start_paused = true)]
    async fn whoever_holds_the_most_places_makes_room() {
        let door = Door::default();
        let enter = |net: &str, i: usize| door.enter(ip(&format!("{net}.{}", i % 8))).unwrap();
        let mut crowd: Vec<_> = (0..100).map(|i| enter("192.0.2", i)).collect();
        let one = door.enter(ip("203.0.113.1")).unwrap();
        crowd.extend((0..1000).map(|i| enter("192.0.2", i)));
        assert!(!one.out.is_set());
        // The same for places to pair.
        let pairing = door.enter(ip("203.0.113.1")).unwrap();
        pairing.pairing();
        crowd.extend((0..1000).map(|i| {
            let p = enter("198.51.100", i % 2);
            p.pairing();
            p
        }));
        assert!(!pairing.out.is_set() && !one.out.is_set());
        // One place among the strangers is free, as whoever pairs leaves there.
        assert_eq!(inside(&crowd).len(), 30 + 7);
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_is_known_by_its_address_for_a_day() {
        let door = Door::default();
        let hour = Duration::from_secs(3600);
        door.seen(DeviceId([1; 32]), ip("10.0.0.1"));
        tokio::time::advance(23 * hour).await;
        assert_eq!(
            door.enter(ip("10.0.0.1")).unwrap().from,
            Source::Friend(ip("10.0.0.1"))
        );
        tokio::time::advance(2 * hour).await;
        assert_eq!(
            door.enter(ip("10.0.0.1")).unwrap().from,
            Source::Stranger(ip("10.0.0.1"))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn an_address_is_ignored_for_a_minute_unless_a_device_lives_there() {
        let door = Door::default();
        let fails = |a: &str| door.enter(ip(a)).map(|p| p.misbehaved()).is_some();
        let mut let_in = 0;
        for i in 0..40 {
            let_in += u32::from(fails(&format!("2001:db8::{i}")));
        }
        assert_eq!(let_in, STRIKES);
        tokio::time::advance(STRIKES_FOR).await;
        assert!(fails("2001:db8::1"));

        door.seen(DeviceId([1; 32]), ip("10.0.0.1"));
        assert!((0..100).all(|_| fails("10.0.0.1")));
        // Not once it has been gone for long, or was removed.
        tokio::time::advance(FRIEND_FOR).await;
        assert!(!(0..100).all(|_| fails("10.0.0.1")));
        door.seen(DeviceId([1; 32]), ip("10.0.0.3"));
        door.forget(&DeviceId([1; 32]));
        assert!(!(0..100).all(|_| fails("10.0.0.3")));
    }

    /// Many addresses that each fail once must not hide the one that fails all
    /// the time, whether it began before them or after.
    #[tokio::test(start_paused = true)]
    async fn a_crowd_of_offenders_hides_nobody() {
        let door = Door::default();
        let crowd = |from: u32| {
            for i in from..from + MAX_STRUCK as u32 + 100 {
                door.enter(Ipv4Addr::from((20 << 24) + i).into())
                    .unwrap()
                    .misbehaved();
            }
        };
        let fails = |a: &str| door.enter(ip(a)).map(|p| p.misbehaved()).is_some();
        let before = (0..20).filter(|_| fails("10.0.0.1")).count();
        crowd(0);
        assert_eq!(
            before + (0..100).filter(|_| fails("10.0.0.1")).count(),
            STRIKES as usize
        );
        assert_eq!(
            (0..100).filter(|_| fails("10.0.0.2")).count(),
            STRIKES as usize
        );
        crowd(10_000);
        assert!(!fails("10.0.0.1") && !fails("10.0.0.2"));
        assert!(lock(&door.0).strikes.len() <= MAX_STRUCK);
    }

    #[tokio::test(start_paused = true)]
    async fn getting_in_clears_what_went_wrong_before() {
        let door = Door::default();
        for _ in 0..5 {
            for _ in 0..STRIKES - 1 {
                door.enter(ip("10.0.0.1")).unwrap().misbehaved();
            }
            door.enter(ip("10.0.0.1")).unwrap().succeeded();
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_that_moves_a_lot_does_not_fill_the_memory() {
        let door = Door::default();
        for i in 0..100 {
            door.seen(DeviceId([1; 32]), ip(&format!("10.0.0.{i}")));
        }
        let d = lock(&door.0);
        assert_eq!(d.homes[&DeviceId([1; 32])].len(), MAX_HOMES);
        assert_eq!(d.source(ip("10.0.0.99")), Source::Friend(ip("10.0.0.99")));
        assert_eq!(d.source(ip("10.0.0.1")), Source::Stranger(ip("10.0.0.1")));
    }
}
