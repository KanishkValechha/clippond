use super::*;

/// Whatever somebody copied or cleared while nobody watched comes first.
#[test]
fn nothing_is_taken_or_given_before_we_have_looked() {
    let wait = Verdict::No(Refusal::Clipboard);
    let theirs = copy(&mut fresh(1), "older", 5);
    let take = |s: &mut SyncState, now| s.accept(theirs.meta.clone(), theirs.data.clone(), now, 0);
    for (there, verdict) in [
        (Some("newer"), Verdict::No(Refusal::Older)),
        (None, Verdict::Take),
    ] {
        let mut s = SyncState::new(dev(2));
        assert_eq!(take(&mut s, 10), wait);
        assert!(s.is_looking(10) && !s.is_looking(LOOKING_MS));
        assert!(s.found(Generation(3), None, there.is_none(), 20, 20));
        assert!(!s.is_looking(20));
        assert_eq!(take(&mut s, 30), verdict, "{there:?}");
    }
    // After a pause it is the same.
    let mut s = fresh(2);
    copy(&mut s, "one-time code", 5);
    s.changed(Generation(1));
    let known = s.to_remember(6, 6);
    s.look_again(6);
    assert!(s.told(6).is_none() && s.shown().is_none());
    assert_eq!(s.to_remember(6, 6), known);
    s.copy_again(7, 7);
    // It has been cleared.
    assert!(s.found(Generation(2), None, true, 8, 8));
    assert!(s.told(8).unwrap().private);
    assert_eq!(take(&mut s, 9), Verdict::No(Refusal::Older));
    // Nothing says that others are waiting for this.
    assert!(!s.found(Generation(3), None, false, 9, 9));
}

/// Only a clip that was there before the first look could be from any time.
#[test]
fn an_old_clip_fetched_during_a_pause_is_a_copy() {
    let (mut a, mut b) = (fresh(1), fresh(2));
    let old = copy(&mut a, "old", 1000);
    give(&mut b, &old, 1000);
    let other = copy(&mut a, "other", 2000);
    give(&mut b, &other, 2000);
    let third = copy(&mut a, "third", 3000);
    b.look_again(5000);
    b.found(Generation(9), Some(old.meta.id), false, 5000, 5000);
    let older = Verdict::No(Refusal::Older);
    assert_eq!(b.offer(&third.meta, 5000, 0), older);
    // Seen again it is no news, and after a restart it is still known.
    assert!(b.is_ours(&old.meta.id, Generation(10)));
    let known = b.to_remember(6000, 6000);
    let mut b = SyncState::new(dev(2));
    b.recall(known);
    b.found(Generation(10), Some(old.meta.id), false, 7000, 7000);
    assert_eq!(b.offer(&third.meta, 7000, 0), older);
    // The one we wrote last is no copy.
    let last = copy(&mut a, "last", 8000);
    give(&mut b, &last, 8000);
    b.look_again(9000);
    b.found(Generation(12), Some(last.meta.id), false, 9000, 9000);
    assert_eq!(b.told(9000).unwrap().rank(), last.meta.rank());
}

/// An app clears the clipboard, and writes to it only during a pause.
#[test]
fn what_fills_an_empty_clipboard_during_a_pause_is_a_copy() {
    for noticed in [false, true] {
        let mut b = fresh(2);
        if noticed {
            b.notice(Some(Generation(3)), 1000, 1000, 1000);
            b.noticed(Generation(3), true);
        } else {
            b.found(Generation(3), None, true, 1000, 1000);
        }
        let theirs = copy(&mut fresh(1), "older", 2000);
        b.look_again(5000);
        b.found(Generation(3), None, false, 5000, 5000);
        let older = Verdict::No(Refusal::Older);
        assert_eq!(b.offer(&theirs.meta, 5000, 0), older, "{noticed}");
        // The next pause finds what we know already.
        let theirs = copy(&mut fresh(1), "newer", 6000);
        b.look_again(8000);
        b.found(Generation(3), None, false, 8000, 8000);
        assert_ne!(b.offer(&theirs.meta, 8000, 0), older, "{noticed}");
    }
}

/// It never got as far as looking, so what it knew still holds.
#[test]
fn a_very_short_run_forgets_nothing() {
    let mut s = fresh(2);
    give(&mut s, &copy(&mut fresh(1), "x", 5), 6);
    let known = s.to_remember(7, 7);
    assert!(known.is_some());
    let mut s = SyncState::new(dev(2));
    s.recall(known);
    assert_eq!(s.to_remember(8, 8), known);
}

#[test]
fn every_copy_is_a_new_one() {
    let mut s = fresh(1);
    let ids = ["a", "a", "b", "a"].map(|x| copy(&mut s, x, 5).meta.rank());
    assert!(ids.is_sorted_by(|a, b| a < b));
}

#[test]
fn a_copy_counts_from_when_it_was_noticed() {
    let (mut a, mut b) = (fresh(1), fresh(2));
    let id = b.notice(Some(Generation(2)), 1000, 1000, 1000);
    assert!(b.told(1000).unwrap().private);
    let earlier = copy(&mut a, "earlier", 900);
    assert_eq!(give(&mut b, &earlier, 1100), Verdict::No(Refusal::Older));
    let later = copy(&mut a, "later", 1500);
    assert_eq!(give(&mut b, &later, 1600), Verdict::Take);
    // The app took two seconds to hand it over.
    assert!(b.read(id, t("slow"), 3000, None).is_none());
    assert_eq!(holds(&b), later.meta.id);
    // Without anything later it keeps its place.
    let id = b.notice(Some(Generation(5)), 4000, 4000, 4000);
    let slow = b.read(id, t("slow"), 6000, None).unwrap();
    assert_eq!(slow.meta.stamp.ms, 4000);
}

#[test]
fn what_was_there_before_us_is_never_replaced_by_something_older() {
    let mut a = fresh(1);
    let older = copy(&mut a, "older", 1000);
    // Unknown content counts as new.
    let mut b = fresh(2);
    b.found(Generation(7), None, false, 5000, 5000);
    assert_eq!(
        b.offer(&older.meta, 6000, 5000),
        Verdict::No(Refusal::Older)
    );
    // Our own clip from before counts as old, and so does nothing at all.
    for (own, empty) in [(Some(ClipId([1; 16])), false), (None, true)] {
        let mut b = SyncState::new(dev(2));
        b.found(Generation(7), own, empty, 5000, 5000);
        assert_eq!(b.offer(&older.meta, 6000, 5000), Verdict::Take);
    }
    // But if we held a clip and now there is none, the user is rid of it.
    let mut b = fresh(2);
    let mine = copy(&mut b, "a one-time code", 2000);
    b.found(Generation(7), None, true, 5000, 5000);
    assert!(b.told(5000).unwrap().private);
    for old in [&older, &mine] {
        assert_eq!(b.offer(&old.meta, 6000, 0), Verdict::No(Refusal::Older));
    }
    // Hearing about it from others brings back what we forgot.
    let mut b = SyncState::new(dev(2));
    b.found(Generation(7), Some(older.meta.id), false, 5000, 5000);
    assert_eq!(b.told(5000).unwrap().age_ms, u64::MAX);
    b.heard(&a.told(6000).unwrap(), 6000);
    assert_eq!(b.told(6000).unwrap().rank(), older.meta.rank());
    assert_eq!(b.told(6000).unwrap().age_ms, 5000);
    // Looking again without a change in between tells us nothing new.
    let before = holds(&a);
    a.changed(Generation(3));
    a.found(Generation(3), None, false, 9000, 9000);
    assert_eq!(holds(&a), before);
}

#[test]
fn a_rewriting_tool_is_stopped_after_three_goes() {
    let (mut s, mut other) = (fresh(1), fresh(2));
    let mut sent = 0;
    for i in 0..10u64 {
        let now = 1000 + i * 100;
        give(&mut s, &copy(&mut other, &format!("in {i}"), now), now);
        // Rewritten by software: the user's last input is long ago.
        if s.local_copy(t(&format!("out {i}")), now + 5, now + 5, now + 5, Some(10))
            .is_some()
        {
            sent += 1;
        }
    }
    assert_eq!(sent, 2);
    assert!(s.breaker_tripped());
    assert!(
        s.local_copy(t("by hand"), 9000, 9000, 9000, Some(8999))
            .is_some()
    );
}

#[test]
fn a_rewriting_tool_is_trusted_again_once_it_is_calm() {
    let (mut s, mut other) = (fresh(1), fresh(2));
    let mut rewrite = |s: &mut SyncState, now: u64| {
        give(s, &copy(&mut other, &format!("in {now}"), now), now);
        s.local_copy(t(&format!("out {now}")), now + 5, now + 5, now + 5, None)
    };
    for i in 0..4 {
        rewrite(&mut s, 1000 + i * 100);
    }
    // Nobody can tell whether these are by hand, and they keep coming.
    for i in 1..4 {
        assert!(rewrite(&mut s, i * 50_000).is_none());
    }
    assert!(
        s.local_copy(t("x"), 200_000, 200_000, 200_000, None)
            .is_none()
    );
    assert!(
        s.local_copy(t("x"), 210_100, 210_100, 210_100, None)
            .is_some()
    );
    assert!(!s.breaker_tripped());
}

#[test]
fn quick_copies_by_hand_are_all_sent() {
    let (mut s, mut other) = (fresh(1), fresh(2));
    for i in 0..10u64 {
        let now = 1000 + i * 100;
        give(&mut s, &copy(&mut other, &format!("in {i}"), now), now);
        let at = now + 50;
        let sent = s.local_copy(t(&format!("out {i}")), at, at, at, Some(now + 40));
        give(&mut other, &sent.unwrap(), at);
    }
}

#[test]
fn our_own_write_coming_back_is_not_a_copy() {
    let (mut a, mut b) = (fresh(1), fresh(2));
    let rich = t("x").with(Format::Html, "<b>x</b>");
    let c = a.local_copy(rich.clone(), 1, 1, 1, None).unwrap();
    give(&mut b, &c, 1000);
    for echo in [rich.clone(), t("x"), t("x")] {
        assert!(b.local_copy(echo, 1100, 1100, 1100, None).is_none());
        assert_eq!(holds(&b), c.meta.id);
    }
    // Two events, of which only the second could be read.
    b.notice(None, 1200, 1200, 1200);
    assert!(b.local_copy(t("x"), 1201, 1201, 1201, None).is_none());
    assert_eq!(holds(&b), c.meta.id);
    // Later on, or with other content, somebody must have copied it.
    assert!(b.local_copy(t("x"), 5000, 5000, 5000, Some(5000)).is_some());
    // What was copied here is no echo, however quick.
    assert!(a.local_copy(rich, 2, 2, 2, None).is_some());
}

#[test]
fn a_clip_that_was_asked_for_is_new_again() {
    let mut s = fresh(1);
    let c = copy(&mut s, "x", 1);
    s.copy_again(HOUR, HOUR);
    let told = s.told(HOUR).unwrap();
    assert!(told.rank() > c.meta.rank() && told.id != c.meta.id && !told.private);
    assert_eq!(told.age_ms, 0);
    // A secret is not to be had this way.
    s.notice(None, HOUR, HOUR, HOUR);
    s.copy_again(HOUR, HOUR);
    assert!(s.told(HOUR).unwrap().private);
}

#[test]
fn a_clip_we_wrote_is_known_again_after_a_restart() {
    let (mut a, mut b) = (fresh(1), fresh(2));
    let older = copy(&mut a, "older", 1000);
    let newer = copy(&mut a, "newer", 5000);
    give(&mut b, &newer, 5000);
    // By now it has another name, and the clipboard still shows the first.
    let again = copy(&mut a, "newer", 6000);
    assert_eq!(give(&mut b, &again, 6000), Verdict::Have);
    let known = b.to_remember(8000, 8000);
    let started = |known| {
        let mut b = SyncState::new(dev(2));
        b.recall(known);
        // The computer restarted as well, so the boot clock did.
        b.found(Generation(1), Some(newer.meta.id), false, 9000, 70);
        b
    };
    let mut back = started(known);
    assert_eq!(back.told(70).unwrap().stamp, again.meta.stamp);
    assert_eq!(back.offer(&older.meta, 80, 0), Verdict::No(Refusal::Older));
    // The shared clock was an hour ahead. It must not go back, or a clip
    // from before the restart would beat what is copied now.
    let mut fast = fresh(3);
    give(&mut fast, &copy_at(&mut a, "newer", 7000, HOUR), 7000);
    let mut b = SyncState::new(dev(3));
    b.recall(fast.to_remember(8000, 8000));
    b.found(
        Generation(1),
        fast.current.as_ref().unwrap().marker,
        false,
        9000,
        70,
    );
    assert_eq!(b.clock_ms(70), 9000 + HOUR);
    // Our own clock was an hour slow, and is put right before the restart.
    // The clip moves along, as it would have without one.
    let mut slow = fresh(3);
    let clip = copy(&mut fresh(4), "newest", 9000);
    give(&mut slow, &clip, 9000);
    let mut b = SyncState::new(dev(3));
    b.recall(slow.to_remember(10_000 + HOUR, 10_000));
    b.found(Generation(1), Some(clip.meta.id), false, 11_000 + HOUR, 70);
    assert_eq!(b.told(70).unwrap().stamp.ms, clip.meta.stamp.ms + HOUR);
    // Without a note, or with one about another clip, we know nothing.
    let other = Known {
        marker: ClipId([9; 16]),
        ..known.unwrap()
    };
    for known in [None, Some(other)] {
        assert_eq!(started(known).offer(&older.meta, 80, 0), Verdict::Take);
    }
    // What the user copied has no marker, and nothing is noted.
    copy(&mut b, "mine", 9000);
    assert_eq!(b.to_remember(9000, 9000), None);
}
