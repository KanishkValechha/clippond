//! A helper that dies, freezes, never works or starts slowly.

use super::*;

#[test]
fn a_helper_killed_from_outside_is_replaced() {
    let (mut rig, events) = MacRig::heard(20);
    for i in 0..5 {
        let old = rig.helper();
        signal(old, libc::SIGKILL);
        let killed = Instant::now();
        // Copied while nobody looks.
        rig.app.copy_text(format!("{i}"));
        let s = changed(&events);
        println!("noticed {:?} after the kill", killed.elapsed());
        assert!(killed.elapsed() < ms(1500));
        assert!(s.age_at_most < ms(4000));
        let got = rig
            .clipboard
            .read(s.generation, &[Format::Text], Limits::default());
        assert_eq!(got, Ok(ClipData::text(format!("{i}"))));
        assert_ne!(rig.helper(), old);
        assert!(!is_running(old), "nobody buried it");
        // One that is about to be asked for something.
        signal(rig.helper(), libc::SIGKILL);
        let done = rig
            .clipboard
            .write(&ClipData::text("x"), ClipId([1; 16]), s.generation);
        assert!(matches!(done, Ok(WriteOutcome::Written(_))), "{done:?}");
    }
    // Frozen, with more to write than a pipe holds.
    signal(rig.helper(), libc::SIGSTOP);
    let start = Instant::now();
    let big = ClipData::png(noise(5 << 20, 1));
    assert!(rig.write(&big, ClipId([2; 16])).is_err());
    assert!(start.elapsed() < ms(3500));
    assert!(rig.write(&big, ClipId([2; 16])).is_ok());
}

/// Nothing changed while it was away, so there is nothing to say.
#[test]
fn a_new_helper_repeats_nothing() {
    let (mut rig, events) = MacRig::heard(20);
    rig.app.copy_text("x");
    changed(&events);
    for paused in [false, true] {
        if paused {
            rig.clipboard.set_activity(Activity::Paused);
        }
        let old = rig.helper();
        signal(old, libc::SIGKILL);
        gone_within(old, ms(1000));
        assert_eq!(
            events.recv_timeout(ms(600)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
    }
    rig.app.copy_text("during the pause");
    rig.clipboard.set_activity(Activity::Active);
    assert!(matches!(
        events.recv_timeout(ms(2000)),
        Ok(Event::Current(_))
    ));
}

#[test]
fn a_helper_that_never_works_is_admitted() {
    let name = unique_name();
    let mut o = options(&name, 20);
    o.helper = "/usr/bin/true".into();
    let c = MacClipboard::start(o).unwrap();
    let start = Instant::now();
    while c.access() == Access::Allowed {
        assert!(start.elapsed() < ms(5000));
        std::thread::sleep(ms(10));
    }
    assert!(matches!(c.access(), Access::Unsupported(_)));
    assert!(
        c.write(&ClipData::text("x"), ClipId([1; 16]), Generation(0))
            .is_err()
    );
    let mut o = options(&name, 20);
    o.helper = "/nonexistent".into();
    assert!(MacClipboard::start(o).is_err());
}

#[test]
fn a_write_is_not_repeated_after_a_crash() {
    let world = World {
        die_after_write: true,
        ..World::default()
    };
    let mut rig = MacRig::inside(world, Some(20));
    let events = rig.hear();
    let g = rig.app.act(Act::Contents).generation;
    let done = rig
        .clipboard
        .write(&ClipData::text("ours"), ID, Generation(g));
    assert_eq!(done, Ok(WriteOutcome::Written(Generation(g + 1))));
    assert_eq!(rig.text(), Some(fingerprint(b"ours")));
    let how = std::fs::read_to_string(World::writes(&rig.app.pasteboard)).unwrap();
    assert_eq!(how.lines().count(), 1);
    while let Ok(e) = events.recv_timeout(ms(300)) {
        assert!(
            matches!(&e, Event::Changed(s) if s.own_clip == Some(ID)),
            "{e:?}"
        );
    }
}

#[test]
fn a_large_clip_costs_no_memory_for_long() {
    let (mut rig, events) = MacRig::heard(100);
    let first = rig.helper();
    let big = ClipData::png(noise(50 << 20, 1));
    rig.write(&big, ID).unwrap();
    gone_within(first, ms(5000));
    silent(&events, ms(500));
    assert_ne!(rig.helper(), first);
    rig.app.copy_text("x");
    changed(&events);
}

#[test]
fn a_long_pause_is_not_held_against_a_helper() {
    let (rig, events) = MacRig::heard(100);
    let helper = rig.helper();
    rig.clipboard.set_activity(Activity::Paused);
    std::thread::sleep(ms(7000));
    for _ in 0..20 {
        rig.clipboard.set_activity(Activity::Active);
        assert!(matches!(
            events.recv_timeout(ms(5000)),
            Ok(Event::Current(_))
        ));
        assert_eq!(rig.helper(), helper);
        rig.clipboard.set_activity(Activity::Paused);
    }
}

#[test]
fn a_frozen_helper_is_replaced_before_anybody_asks_it() {
    let (mut rig, events) = MacRig::heard(100);
    let frozen = rig.helper();
    // Nothing to report is no reason.
    std::thread::sleep(ms(6500));
    assert_eq!(rig.helper(), frozen);
    signal(frozen, libc::SIGSTOP);
    rig.app.copy_text("x");
    gone_within(frozen, ms(6500));
    let s = changed(&events);
    assert!(s.age_at_most > ms(4000), "{:?}", s.age_at_most);
    assert_eq!(rig.read(&s), Ok(ClipData::text("x")));

    // While paused nobody listens for it, and nobody needs it.
    rig.clipboard.set_activity(Activity::Paused);
    std::thread::sleep(ms(100));
    let frozen = rig.helper();
    signal(frozen, libc::SIGSTOP);
    std::thread::sleep(ms(6000));
    assert_eq!(rig.helper(), frozen);
    rig.clipboard.set_activity(Activity::Active);
    gone_within(frozen, ms(6500));
    assert!(matches!(
        events.recv_timeout(ms(5000)),
        Ok(Event::Current(_))
    ));
}

#[test]
fn a_helper_that_only_says_it_is_ready_is_not_believed() {
    // Nobody listens yet, so it has nothing to do before it dies.
    let world = World {
        die_after_ms: Some(150),
        ..World::default()
    };
    let mut rig = MacRig::inside(world, Some(20));
    let c = &rig.clipboard;
    let gave_up = |a: &Access| matches!(a, Access::Unsupported(_));
    let start = Instant::now();
    while !gave_up(&c.access()) {
        assert!(start.elapsed() < ms(15_000), "nobody noticed");
        std::thread::sleep(ms(5));
    }
    // Through some more of them.
    let start = Instant::now();
    while start.elapsed() < ms(4000) {
        assert!(gave_up(&c.access()), "{:?}", c.access());
        std::thread::sleep(ms(1));
    }
    rig.change(|w| w.die_after_ms = None);
    let (tell, events) = mpsc::channel();
    rig.clipboard.subscribe(Box::new(move |e| _ = tell.send(e)));
    let start = Instant::now();
    while rig.clipboard.access() != Access::Allowed {
        assert!(start.elapsed() < ms(15_000), "it never recovered");
        std::thread::sleep(ms(5));
    }
    assert_eq!(
        events.recv_timeout(ms(1000)),
        Ok(Event::AccessChanged(Access::Allowed))
    );
}

#[test]
fn a_helper_that_starts_slowly_gets_there() {
    let world = World {
        slow_start_ms: 4000,
        ..World::default()
    };
    let mut rig = MacRig::inside(world, Some(20));
    let first = rig.helper();
    let start = Instant::now();
    let clip = ClipData::text("x");
    assert!(rig.write(&clip, ID).is_err());
    assert!(start.elapsed() < ms(3500), "{:?}", start.elapsed());
    let done = rig.write(&clip, ID);
    assert!(matches!(done, Ok(WriteOutcome::Written(_))), "{done:?}");
    assert_eq!(rig.helper(), first);
    // A read is no reason to give up on the clip either.
    let Ok(WriteOutcome::Written(g)) = done else {
        unreachable!()
    };
    signal(first, libc::SIGKILL);
    gone_within(first, ms(1000));
    let read = |timeout| {
        rig.clipboard.read(
            g,
            &[Format::Text],
            Limits {
                timeout,
                ..Limits::default()
            },
        )
    };
    assert_eq!(read(ms(500)), Err(ReadError::Gone));
    assert_eq!(read(ms(10_000)), Ok(clip));
}

#[test]
fn the_systems_own_pasteboards_are_refused() {
    for name in ["Apple CFPasteboard find", ""] {
        assert!(MacClipboard::start(options(name, 20)).is_err(), "{name}");
        let helper = Command::new(HELPER)
            .args(["--pasteboard", name])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert_eq!(helper.status.code(), Some(2), "{name}");
    }
}

#[test]
fn a_sink_may_fail_and_may_change_how_closely_to_look() {
    let mut rig = MacRig::every(20, Access::Allowed);
    let (tell, events) = mpsc::channel();
    let changes = AtomicUsize::new(0);
    rig.clipboard.subscribe(Box::new(move |e| {
        let change = matches!(e, Event::Changed(_));
        tell.send(e).unwrap();
        assert!(!change || changes.fetch_add(1, Relaxed) > 0, "on purpose");
    }));
    assert!(matches!(
        events.recv_timeout(ms(5000)),
        Ok(Event::Current(_))
    ));
    rig.app.copy_text("fails");
    changed(&events);
    rig.app.copy_text("after it failed");
    assert_eq!(
        rig.read(&changed(&events)),
        Ok(ClipData::text("after it failed"))
    );

    let name = unique_name();
    let mut app = OtherApp::start(Path::new(OTHER_APP), &name);
    let c = Arc::new(MacClipboard::start(options(&name, 60_000)).unwrap());
    let (tell, events) = mpsc::channel();
    let me = Arc::downgrade(&c);
    c.subscribe(Box::new(move |e| {
        if let Some(c) = me.upgrade() {
            c.set_activity(Activity::Background);
            c.set_activity(Activity::Active);
        }
        tell.send(e).unwrap();
    }));
    assert!(matches!(
        events.recv_timeout(ms(5000)),
        Ok(Event::Current(_))
    ));
    // It hears of this copy only in the middle of the write.
    let old = app.act(Act::Contents).generation;
    app.copy_text("theirs");
    let start = Instant::now();
    let done = c.write(&ClipData::text("x"), ID, Generation(old));
    assert_eq!(done, Ok(WriteOutcome::Superseded));
    assert!(start.elapsed() < ms(1000), "{:?}", start.elapsed());
}
