use super::*;

#[test]
fn a_write_waits_for_a_look() {
    let mut s = fresh(2);
    let c = copy(&mut fresh(1), "x", 5);
    assert_eq!(
        s.accept(c.meta.clone(), c.data.clone(), 6, 0),
        Verdict::Take
    );
    s.look_again(6);
    assert_eq!(s.begin_write(&c.meta.id), None);
    s.found(Generation(4), None, true, 7, 7);
    assert_eq!(s.begin_write(&c.meta.id), Some(Generation(4)));
    // Found before the write has returned.
    s.look_again(7);
    s.found(Generation(5), Some(c.meta.id), false, 8, 8);
    assert!(s.written(c.meta.id, Generation(5), 9));
    assert_eq!(s.told(9).unwrap().rank(), c.meta.rank());
}

/// The clipboard still shows the one before, so that is what we hold.
#[test]
fn a_failed_write_changes_nothing() {
    let (mut a, mut b) = (fresh(1), fresh(2));
    let [first, second, third] = [1, 2, 3].map(|n| copy(&mut a, &n.to_string(), n * 1000));
    give(&mut b, &first, 3000);
    let known = b.to_remember(3000, 3000);
    // The third overtakes the second, and neither gets there.
    for c in [&second, &third] {
        b.accept(c.meta.clone(), c.data.clone(), 3000, 0);
        assert_eq!((b.told(3000), b.to_remember(3000, 3000)), (None, known));
    }
    b.not_written(&second.meta.id);
    b.begin_write(&third.meta.id).unwrap();
    b.gave_up(&third.meta.id);
    assert_eq!(b.told(3000).unwrap().rank(), first.meta.rank());
    assert_eq!(b.offer(&second.meta, 3000, 0), Verdict::Take);
    // The second is being written as the third arrives, which then fails.
    b.accept(second.meta.clone(), second.data.clone(), 3000, 0);
    let over = b.begin_write(&second.meta.id).unwrap();
    b.accept(third.meta.clone(), third.data.clone(), 3000, 0);
    assert!(!b.written(second.meta.id, Generation(over.0 + 1), 3000));
    b.begin_write(&third.meta.id).unwrap();
    b.gave_up(&third.meta.id);
    assert_eq!(b.told(3000).unwrap().rank(), second.meta.rank());
}

/// We gave up on a write, and then it turns out to have worked.
#[test]
fn a_write_that_worked_after_all_is_no_copy() {
    for paused in [false, true] {
        let (mut a, mut b) = (fresh(1), fresh(2));
        let c = copy(&mut a, "x", 1000);
        b.accept(c.meta.clone(), c.data.clone(), 1000, 0);
        b.begin_write(&c.meta.id).unwrap();
        b.gave_up(&c.meta.id);
        assert_eq!(b.told(1000), None);
        if paused {
            b.look_again(3000);
            b.found(Generation(1), Some(c.meta.id), false, 3000, 3000);
        } else {
            assert!(b.is_ours(&c.meta.id, Generation(1)));
        }
        assert_eq!(b.told(3000).unwrap().rank(), c.meta.rank());
        assert_eq!(b.offer(&c.meta, 3000, 0), Verdict::Have);
        let next = copy(&mut a, "y", 2000);
        assert_eq!(b.offer(&next.meta, 3000, 0), Verdict::Take);
        // From now on it takes a person to bring it back.
        copy(&mut b, "z", 4000);
        assert!(!b.is_ours(&c.meta.id, Generation(5)));
    }
    // Meanwhile something older was on its way.
    let (mut a, mut b) = (fresh(1), fresh(2));
    let [older, c] = [1, 2].map(|n| copy(&mut a, &n.to_string(), n * 1000));
    b.accept(c.meta.clone(), c.data.clone(), 2000, 0);
    b.begin_write(&c.meta.id).unwrap();
    b.gave_up(&c.meta.id);
    b.accept(older.meta.clone(), older.data.clone(), 2000, 1000);
    assert!(b.is_ours(&c.meta.id, Generation(1)));
    assert_eq!(b.begin_write(&older.meta.id), None);
    assert_eq!(b.told(3000).unwrap().rank(), c.meta.rank());
    // Something else was copied before it turned up.
    let (mut a, mut b) = (fresh(1), fresh(2));
    let c = copy(&mut a, "x", 1000);
    b.accept(c.meta.clone(), c.data.clone(), 1000, 0);
    b.begin_write(&c.meta.id).unwrap();
    b.gave_up(&c.meta.id);
    b.notice(Some(Generation(4)), 2000, 2000, 2000);
    assert!(!b.is_ours(&c.meta.id, Generation(5)));
}

/// It worked the second time, so it is no longer one that failed.
#[test]
fn a_clip_that_failed_at_first_can_be_fetched() {
    for heard_first in [false, true] {
        for paused in [false, true] {
            let (mut a, mut b) = (fresh(1), fresh(2));
            let c = copy(&mut a, "x", 1000);
            b.accept(c.meta.clone(), c.data.clone(), 1000, 0);
            b.begin_write(&c.meta.id).unwrap();
            b.gave_up(&c.meta.id);
            b.accept(c.meta.clone(), c.data.clone(), 2000, 1000);
            let over = b.begin_write(&c.meta.id).unwrap();
            let g = Generation(over.0 + 1);
            if heard_first {
                assert!(b.is_ours(&c.meta.id, g));
            }
            assert!(b.written(c.meta.id, g, 2000));
            give(&mut b, &copy(&mut a, "y", 3000), 3000);
            // The user brings it back from a clipboard history.
            if paused {
                b.look_again(4000);
                b.found(Generation(9), Some(c.meta.id), false, 5000, 5000);
                let older = copy(&mut a, "z", 4500);
                let no = Verdict::No(wire::Refusal::Older);
                assert_eq!(b.offer(&older.meta, 5000, 500), no);
            } else {
                assert!(!b.is_ours(&c.meta.id, Generation(9)));
            }
        }
    }
}

#[test]
fn the_later_stamp_wins_in_whatever_order_clips_arrive() {
    let mut from = [fresh(1), fresh(2), fresh(3)];
    // Two of them at the same instant.
    let clips: Vec<_> = [500, 500, 400]
        .iter()
        .zip(&mut from)
        .map(|(at, s)| copy(s, "x", *at))
        .collect();
    let last = clips.iter().max_by_key(|c| c.meta.rank()).unwrap().meta.id;
    for order in [
        [0, 1, 2],
        [2, 1, 0],
        [1, 0, 2],
        [1, 2, 0],
        [0, 2, 1],
        [2, 0, 1],
    ] {
        let mut s = fresh(9);
        for i in order {
            give(&mut s, &clips[i], 600);
            give(&mut s, &clips[order[0]], 600);
        }
        assert_eq!(holds(&s), last);
    }
}

#[test]
fn a_clip_we_hold_is_not_written_again() {
    let (mut a, mut b) = (fresh(1), fresh(2));
    let c = copy(&mut a, "x", 1);
    assert_eq!(
        b.accept(c.meta.clone(), c.data.clone(), 1, 0),
        Verdict::Take
    );
    assert_eq!(b.offer(&c.meta, 1, 0), Verdict::Coming);
    b.begin_write(&c.meta.id).unwrap();
    b.written(c.meta.id, Generation(4), 1);
    assert_eq!(b.offer(&c.meta, 1, 0), Verdict::Have);
    // With a later stamp, that is what we hold from now on.
    let mut later = c.meta.clone();
    later.stamp.ms = 500;
    assert_eq!(b.offer(&later, 1, 0), Verdict::Have);
    assert_eq!(b.told(1).unwrap().stamp.ms, 500);
    assert_eq!(b.offer(&c.meta, 1, 0), Verdict::Have);
    assert_eq!(b.told(1).unwrap().stamp.ms, 500);
    // Our own clip coming back is a repeat too.
    assert_eq!(a.offer(&c.meta, 1, 0), Verdict::Have);
    // Once something else is there, nothing may claim that it still is.
    copy(&mut b, "y", 600);
    assert_eq!(b.offer(&later, 600, 0), Verdict::No(Refusal::Older));
    later.stamp.ms = 700;
    assert_eq!(b.offer(&later, 700, 0), Verdict::Take);
}

#[test]
fn copying_the_same_again_renames_what_others_hold() {
    let (mut a, mut b) = (fresh(1), fresh(2));
    give(&mut b, &copy(&mut a, "x", 1), 1);
    let again = copy(&mut a, "x", 400_000);
    assert_eq!(b.offer(&again.meta, 400_000, 0), Verdict::Have);
    let told = b.told(400_000).unwrap();
    assert_eq!((told.rank(), told.age_ms), (again.meta.rank(), 0));
    // Not if ours never reached the clipboard, which shows the last one still.
    let third = copy(&mut a, "y", 400_001);
    assert_eq!(
        b.accept(third.meta.clone(), third.data.clone(), 400_001, 0),
        Verdict::Take
    );
    b.not_written(&third.meta.id);
    assert_eq!(b.told(400_001).unwrap().rank(), again.meta.rank());
    let fourth = copy(&mut a, "y", 400_002);
    assert_eq!(b.offer(&fourth.meta, 400_002, 0), Verdict::Take);
    assert_eq!(b.offer(&third.meta, 400_002, 0), Verdict::Take);
}

/// Otherwise we would pass our content on under sizes that don't fit it, or ask
/// again and again for content that can't exist.
#[test]
fn a_known_hash_with_other_formats_or_sizes_is_refused() {
    let (mut a, mut b) = (fresh(1), fresh(2));
    let ours = copy(&mut a, "x", 1);
    let again = copy(&mut a, "x", 1000);
    let refuses_wrong_ones = |b: &mut SyncState| {
        for wrong in [
            vec![(Format::Text, 2)],
            vec![(Format::Html, 1)],
            vec![(Format::Text, 1), (Format::Html, 1)],
        ] {
            let mut m = again.meta.clone();
            m.parts = wrong;
            assert_eq!(b.offer(&m, 1000, 0), Verdict::No(Refusal::Damaged));
            let held = b.current.as_ref().unwrap().clip.as_ref().unwrap();
            assert_eq!(held.meta, ours.meta);
        }
    };
    b.accept(ours.meta.clone(), ours.data.clone(), 1, 0);
    refuses_wrong_ones(&mut b);
    b.begin_write(&ours.meta.id).unwrap();
    b.written(ours.meta.id, Generation(4), 1);
    refuses_wrong_ones(&mut b);
    b.unwatched = true;
    refuses_wrong_ones(&mut b);
    assert_eq!(b.offer(&again.meta, 1000, 0), Verdict::Take);
    b.unwatched = false;
    assert_eq!(b.offer(&again.meta, 1000, 0), Verdict::Have);
}

#[test]
fn stale_clips_are_refused() {
    let (mut a, mut b) = (fresh(1), fresh(2));
    let c = copy(&mut a, "x", 1);
    assert_eq!(b.offer(&c.meta, 1, STALE_MS), Verdict::Take);
    assert_eq!(
        b.offer(&c.meta, 1, STALE_MS + 1),
        Verdict::No(Refusal::Stale)
    );
}

#[test]
fn a_write_replaces_only_what_we_knew_of() {
    let (mut a, mut b) = (fresh(1), fresh(2));
    b.changed(Generation(3));
    let c = copy(&mut a, "x", 1);
    b.accept(c.meta.clone(), c.data.clone(), 1, 0);
    assert_eq!(b.begin_write(&c.meta.id), Some(Generation(3)));
    // The user copies while we write, and we hear of that first.
    b.notice(Some(Generation(5)), 2, 2, 2);
    assert!(!b.written(c.meta.id, Generation(4), 3));
    assert_eq!(b.generation, Some(Generation(5)));
    assert_eq!(b.begin_write(&c.meta.id), None);
}

#[test]
fn a_clip_from_a_removed_device_is_forgotten() {
    let (mut a, mut b) = (fresh(1), fresh(2));
    let c = copy(&mut a, "x", 1);
    b.accept(c.meta.clone(), c.data.clone(), 1, 0);
    b.not_written(&c.meta.id);
    assert!(b.begin_write(&c.meta.id).is_none());
    assert_eq!(b.told(1), None);
    b.copy_again(2, 2);
    assert!(b.current.is_none() && b.replaced.is_none());
}

#[test]
fn a_clip_that_came_late_does_not_pass_a_newer_one() {
    // It was stuck for 2 s on its way, so we take it for younger than it is.
    // Then we learn that the clocks are 2 s ahead of what we thought.
    let (mut a, mut b) = (fresh(1), fresh(2));
    let one = copy(&mut a, "one", 10_000);
    b.observe(10_000, 12_000, 10_000);
    give(&mut b, &one, 12_000);
    let two = copy(&mut a, "two", 11_900);
    b.observe(a.clock_ms(12_100), 12_100, 10_100);
    assert_eq!(give(&mut b, &two, 12_100), Verdict::Take);
    // An hour is no delay. The clip came from a device with a slow clock,
    // and its own device may be gone. It is still the later copy.
    let (mut slow, mut right) = (fresh(3), fresh(4));
    let earlier = copy_at(&mut right, "earlier", 1000, HOUR);
    let later = copy(&mut slow, "later", 9000);
    let mut c = fresh(5);
    c.observe(9000, 9000, 9000);
    give(&mut c, &later, 9000);
    assert!(c.observe(right.clock_ms(10_000), 10_000, 10_000));
    assert_eq!(give(&mut c, &earlier, 10_000), Verdict::No(Refusal::Older));
    let later = c.current.as_ref().unwrap().clip.clone().unwrap();
    assert_eq!(give(&mut right, &later, 10_000), Verdict::Take);
}

#[test]
fn our_marker_on_the_clipboard_is_ours_only_while_it_should_be() {
    let (mut a, mut b) = (fresh(1), fresh(2));
    let (x, y) = (copy(&mut a, "x", 1), copy(&mut a, "y", 2));
    // Reported before the write returns,
    b.accept(x.meta.clone(), x.data.clone(), 3, 0);
    b.begin_write(&x.meta.id).unwrap();
    assert!(b.is_ours(&x.meta.id, Generation(1)));
    assert!(b.written(x.meta.id, Generation(1), 3));
    // and long after, when the next clip is there. That must not look like
    // the state to write over.
    give(&mut b, &y, 4);
    assert!(b.is_ours(&x.meta.id, Generation(1)));
    assert_eq!(b.generation, Some(Generation(2)));
    // A clipboard history that puts ours back, marker and all, is the user
    // choosing it. The current one again is nothing new.
    assert!(!b.is_ours(&x.meta.id, Generation(3)));
    assert!(b.is_ours(&y.meta.id, Generation(4)));
    assert_eq!(b.generation, Some(Generation(4)));
}

#[test]
fn damaged_content_is_refused() {
    let mut s = fresh(1);
    let c = copy(&mut s, "hello", 5);
    assert!(c.meta.assemble(Bytes::from_static(b"hello")).is_some());
    assert!(c.meta.assemble(Bytes::from_static(b"hellp")).is_none());
    assert!(c.meta.assemble(Bytes::from_static(b"hell")).is_none());
}

/// The user may have copied something since, and Android tells us nothing.
#[test]
fn an_unwatched_clipboard_is_always_written() {
    let (mut a, mut b) = (fresh(1), fresh(2));
    b.unwatched = true;
    let first = copy(&mut a, "same", 100);
    give(&mut b, &first, 100);
    assert_eq!(b.offer(&first.meta, 150, 0), Verdict::Have);
    let again = copy(&mut a, "same", 200);
    assert_eq!(b.offer(&again.meta, 200, 0), Verdict::Take);
}

#[test]
fn only_the_old_clip_that_was_asked_for_is_taken() {
    let (mut a, mut b) = (fresh(1), fresh(2));
    let (one, two) = (copy(&mut a, "one", 100), copy(&mut a, "two", 200));
    let (now, age) = (STALE_MS + 1000, STALE_MS + 1);
    assert!(b.ask_for(one.meta.rank(), false));
    assert!(!b.ask_for(one.meta.rank(), false));
    assert!(b.ask_for(one.meta.rank(), true));
    assert_eq!(b.offer(&two.meta, now, age), Verdict::No(Refusal::Stale));
    assert_eq!(b.offer(&one.meta, now, age), Verdict::Take);
    // Another device holds the later one, and that is what we want.
    assert!(b.ask_for(two.meta.rank(), false));
    assert!(!b.ask_for(one.meta.rank(), true));
    assert_eq!(b.offer(&two.meta, now, age), Verdict::Take);
}
