use super::*;

#[test]
fn a_copy_after_seeing_a_clip_beats_it_whatever_the_clocks_say() {
    let (mut ahead, mut behind) = (fresh(9), fresh(1));
    let c = copy_at(&mut ahead, "from the future", 1000, HOUR);
    assert_eq!(give(&mut behind, &c, 1000), Verdict::Take);
    let d = copy(&mut behind, "mine", 1001);
    assert!(d.meta.stamp > c.meta.stamp);
    assert_eq!(give(&mut ahead, &d, 1002), Verdict::Take);
}

#[test]
fn learning_the_time_puts_copies_in_the_order_they_were_made() {
    // Alone, one of them with a clock an hour ahead. That one copied first.
    let (mut ahead, mut right) = (fresh(1), fresh(2));
    let first = copy_at(&mut ahead, "first", 1000, HOUR);
    let second = copy(&mut right, "second", 9000);
    assert!(second.meta.stamp < first.meta.stamp);
    assert!(!ahead.observe(right.clock_ms(20_000), 20_000, 20_000 + HOUR));
    assert!(right.observe(ahead.clock_ms(20_000), 20_000, 20_000));
    let second = right.current.as_ref().unwrap().clip.clone().unwrap();
    assert_eq!(second.meta.stamp.ms, 9000 + HOUR);
    assert_eq!(
        give(&mut right, &first, 20_000),
        Verdict::No(Refusal::Older)
    );
    assert_eq!(give(&mut ahead, &second, 20_000), Verdict::Take);
    // The clocks now run together, without another word.
    let a = copy_at(&mut ahead, "third", 500_000, HOUR);
    assert!(copy(&mut right, "fourth", 500_100).meta.stamp > a.meta.stamp);
}

#[test]
fn small_differences_between_clocks_move_nothing() {
    let mut s = fresh(1);
    let c = copy(&mut s, "x", 1000);
    assert!(!s.observe(2000 + 90, 2000, 2000));
    assert_eq!(s.current.as_ref().unwrap().stamp, c.meta.stamp);
    // A little more is no longer the time that a message takes.
    assert!(s.observe(2000 + 110, 2000, 2000));
    assert_eq!(s.current.as_ref().unwrap().stamp.ms, 1000 + 110);
}

/// Messages can be stuck for seconds, so a small correction says little about
/// a clip from elsewhere. Moving that one could put it after a later copy.
#[test]
fn a_clip_from_elsewhere_moves_only_when_our_clock_was_clearly_wrong() {
    let [mut from, mut to, mut other] = [1, 2, 3].map(fresh);
    let first = copy_at(&mut from, "first", 10_000, HOUR);
    // Our clock learns of the hour from a message that took three seconds,
    // and so did the clip.
    to.observe(HOUR + 10_000, 13_000, 13_000);
    give(&mut to, &first, 13_000);
    let second = copy_at(&mut other, "second", 11_000, HOUR);
    assert!(!to.observe(HOUR + 13_000, 13_000, 13_000));
    assert_eq!(give(&mut to, &second, 13_100), Verdict::Take);
}

#[test]
fn small_corrections_do_not_add_up() {
    // Four seconds at a time, we learn that our clock is 20 s slow. The device
    // the clip came from has gone and can't say so.
    let [mut from, mut us, mut far] = [1, 2, 3].map(fresh);
    let earlier = copy_at(&mut far, "earlier", 1000, 20_000);
    give(&mut us, &copy(&mut from, "later", 9000), 9000);
    for i in 1..=5 {
        us.observe(10_000 + i * 4000, 10_000, 10_000);
    }
    assert_eq!(give(&mut us, &earlier, 10_000), Verdict::No(Refusal::Older));
    // The same for our own copies, which move by less.
    let mut us = fresh(2);
    copy(&mut us, "mine", 9000);
    for i in 1..=9 {
        us.observe(10_000 + i * 90, 10_000, 10_000);
    }
    let stamp = us.current.as_ref().unwrap().stamp.ms;
    assert!(9000 + 9 * 90 - stamp <= CLOSE_MS, "{stamp}");
}

#[test]
fn a_wild_clock_is_followed_in_leaps() {
    const NOW: u64 = 60 * YEAR_MS;
    let mut s = fresh(1);
    // However often it is said, it counts once in five seconds.
    for i in 0..1000 {
        s.observe(u64::MAX, NOW + i, NOW);
    }
    assert_eq!(s.clock_ms(NOW + 999), NOW + LEAP_MS + 999);
    s.observe(u64::MAX, NOW + LEAP_EVERY_MS, NOW);
    assert_eq!(
        s.clock_ms(NOW + LEAP_EVERY_MS),
        NOW + 2 * LEAP_MS + LEAP_EVERY_MS
    );
    // At that rate the numbers last for most of a year.
    const { assert!(u64::MAX / LEAP_MS * LEAP_EVERY_MS > YEAR_MS / 10 * 9) };
    // Our own clock may say what it likes.
    s.observe(NOW + 9 * LEAP_MS, NOW, NOW + 9 * LEAP_MS);
    assert_eq!(s.clock_ms(NOW), NOW + 9 * LEAP_MS);
}

/// One device follows a made-up clock and tells another, which is a little
/// behind and can't follow as far.
#[test]
fn devices_taken_to_different_places_meet_again() {
    const WALL: u64 = 60 * YEAR_MS;
    for behind in [1, 500, HOUR, 300 * 24 * HOUR] {
        let (mut a, mut b) = (fresh(1), fresh(2));
        a.observe(WALL, 50_000, WALL);
        a.observe(WALL + LEAP_MS, 50_000, WALL);
        let first = a
            .local_copy(t("first"), WALL, 50_000, 50_000, None)
            .unwrap();
        // As it reaches the other.
        let mut clip = (*first).clone();
        b.observe(clip.meta.stamp.ms, 50_000, WALL - behind);
        clip.meta.stamp = b.believed(clip.meta.stamp, 50_000);
        assert_eq!(give(&mut b, &clip, 50_000), Verdict::Take);
        assert_eq!(first.meta.stamp.ms - clip.meta.stamp.ms, behind);
        // Later than what `b` was given, but perhaps not by the clock of `a`.
        b.local_copy(t("second"), WALL - behind, 50_020, 50_020, None)
            .unwrap();
        let later = 50_000 + LEAP_EVERY_MS;
        b.observe(a.clock_ms(later), later, WALL - behind);
        assert!(a.clock_ms(later) - b.clock_ms(later) <= CLOSE_MS);
        let second = b.current.as_ref().unwrap().clip.clone().unwrap();
        assert_eq!(give(&mut a, &second, later), Verdict::Take, "{behind}");
    }
}

#[test]
fn only_a_wild_counter_is_absurd() {
    let mut s = fresh(1);
    let mut c = copy(&mut s, "x", 5).meta.to_wire(0, None);
    for (ms, counter, fine) in [
        (5, 0, true),
        (5, MAX_COUNTER, true),
        (u64::MAX, 0, true),
        (5, MAX_COUNTER + 1, false),
    ] {
        (c.stamp_ms, c.stamp_counter) = (ms, counter);
        assert_eq!(ClipMeta::from_wire(&c).is_some(), fine, "{ms} {counter}");
        let told = Told {
            id: new_id(),
            stamp: Stamp { ms, counter },
            age_ms: 0,
            private: true,
        };
        assert_eq!(
            Told::from_wire(&Told::to_wire(Some(told), false, false)).is_some(),
            fine
        );
    }
    assert_eq!(Told::from_wire(&Told::to_wire(None, false, false)), None);
    // Even the last stamp there is can be beaten.
    s.observe(u64::MAX, 5, 5);
    let last = Stamp {
        ms: u64::MAX,
        counter: MAX_COUNTER,
    };
    let stamp = s.believed(last, 5);
    s.heard(
        &Told {
            id: new_id(),
            stamp,
            age_ms: 0,
            private: true,
        },
        5,
    );
    assert!(copy(&mut s, "y", 6).meta.stamp > stamp);
}

#[test]
fn a_full_counter_carries_over() {
    let mut a = fresh(1);
    let stamp = Stamp {
        ms: 100,
        counter: MAX_COUNTER,
    };
    a.heard(
        &Told {
            id: new_id(),
            stamp,
            age_ms: 0,
            private: true,
        },
        5,
    );
    let c = copy(&mut a, "x", 5).meta.to_wire(0, None);
    assert_eq!((c.stamp_ms, c.stamp_counter), (101, 0));
    assert!(ClipMeta::from_wire(&c).is_some());
}
