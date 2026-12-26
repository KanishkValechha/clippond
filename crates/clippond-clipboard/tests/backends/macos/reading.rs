//! Reading from apps that are slow, stuck or gone, and what must stay unread.

use super::*;

#[test]
fn markers_with_older_names_and_the_source() {
    let (mut rig, events) = MacRig::heard(20);
    let text = |s: &str| Content::Text(s.into());
    for (name, wanted) in [
        (
            "com.agilebits.onepassword",
            Flags {
                concealed: true,
                ..Flags::default()
            },
        ),
        (
            "Pasteboard generator type",
            Flags {
                transient: true,
                ..Flags::default()
            },
        ),
        (
            "com.typeit4me.clipping",
            Flags {
                transient: true,
                ..Flags::default()
            },
        ),
        (
            "de.petermaurer.TransientPasteboardType",
            Flags {
                transient: true,
                ..Flags::default()
            },
        ),
    ] {
        rig.app.copy(&[(TEXT, text("x")), (name, text("1"))]);
        assert_eq!(changed(&events).flags, wanted, "{name}");
    }
    rig.app.copy(&[
        (TEXT, text("x")),
        ("org.nspasteboard.source", text("com.example.app")),
    ]);
    assert_eq!(
        changed(&events).source_app.as_deref(),
        Some("com.example.app")
    );
    rig.app.copy(&[("public.url", text("https://a.b/"))]);
    let s = changed(&events);
    assert_eq!(s.formats, [Format::Url]);
    let got = rig
        .clipboard
        .read(s.generation, &[Format::Url], Limits::default());
    assert_eq!(
        got,
        Ok(ClipData::default().with(Format::Url, "https://a.b/"))
    );
}

#[test]
fn an_old_clip_of_ours_is_recognised() {
    let (mut rig, events) = MacRig::heard(20);
    let marker = Content::Text("07".repeat(16));
    rig.app.copy(&[
        (TEXT, Content::Text("x".into())),
        ("app.clippond.clip-id", marker),
    ]);
    assert_eq!(changed(&events).own_clip, Some(ClipId([7; 16])));
}

/// Even the names of the source and the clip have to be asked for, and an
/// app may not answer that either.
#[test]
fn a_marker_that_never_comes() {
    let (mut rig, events) = MacRig::heard(20);
    let first = rig.helper();
    rig.promises(&[SOURCE]);
    // Nothing worth syncing, but it must not hold up what comes next.
    let start = Instant::now();
    let s = changed(&events);
    assert!(s.formats.is_empty());
    // 2 s for giving up, and the rest for another helper.
    let took = start.elapsed();
    assert!(
        took < ms(4000),
        "{took:?}, which an overloaded computer can cause as well"
    );
    assert_ne!(rig.helper(), first);
    rig.clipboard
        .write(&ClipData::text("x"), ClipId([1; 16]), s.generation)
        .unwrap();
    rig.app.die();
    rig.app.copy_text("next");
    assert_eq!(changed(&events).formats, [Format::Text]);
}

/// What it offered goes with it, names and all.
#[test]
fn an_app_that_dies_at_once() {
    let (mut rig, events) = MacRig::heard(20);
    rig.promise(None);
    rig.app.die();
    let s = changed(&events);
    let got = rig
        .clipboard
        .read(s.generation, &[Format::Text], Limits::default());
    assert_eq!(got, Err(ReadError::Gone), "{:?}", s.formats);
}

#[test]
fn a_stuck_app_is_asked_once() {
    let (mut rig, events) = MacRig::heard(20);
    let first = rig.helper();
    rig.promise(None);
    let s = changed(&events);
    let read = || {
        rig.clipboard
            .read(s.generation, &[Format::Text], Limits::default())
    };
    assert_eq!(read(), Err(ReadError::TimedOut));
    let start = Instant::now();
    assert_eq!(read(), Err(ReadError::TimedOut));
    assert!(start.elapsed() < ms(10));
    gone_within(first, ms(1000));
    assert_ne!(rig.helper(), first);
    assert_eq!(
        events.recv_timeout(ms(500)),
        Err(mpsc::RecvTimeoutError::Timeout)
    );
}

/// Somebody copies while a read hangs, and somebody else has a clip to write.
#[test]
fn life_goes_on_during_a_stuck_read() {
    let (mut rig, events) = MacRig::heard(20);
    rig.promise(None);
    let s = changed(&events);
    let id = ClipId([1; 16]);
    std::thread::scope(|scope| {
        let read = scope.spawn(|| (rig.read(&s), Instant::now()));
        std::thread::sleep(ms(100));
        let clip = ClipData::text("ours");
        let done = rig.clipboard.write(&clip, id, s.generation).unwrap();
        assert!(matches!(done, WriteOutcome::Written(_)), "{done:?}");
        // All that it takes on top is another helper. How long that is for
        // people is judged in the end-to-end tests, on a quiet computer.
        let (got, gave_up) = read.join().unwrap();
        assert_eq!(got, Err(ReadError::TimedOut));
        assert!(gave_up.elapsed() < ms(1000), "{:?}", gave_up.elapsed());
    });
    rig.app.die();

    rig.promise(None);
    let s = changed(&events);
    // The app that is stuck can't copy, but another one can.
    let mut second = rig.app.beside();
    std::thread::scope(|scope| {
        let read = || {
            rig.clipboard
                .read(s.generation, &[Format::Text], Limits::default())
        };
        let read = scope.spawn(read);
        std::thread::sleep(ms(200));
        second.copy_text("meanwhile");
        let got = read.join().unwrap();
        assert!(
            matches!(got, Err(ReadError::TimedOut | ReadError::Changed)),
            "{got:?}"
        );
    });
    let next = changed(&events);
    // It may have been copied as long ago as the hang began.
    assert!(next.age_at_most < ms(5000), "{:?}", next.age_at_most);
    let got = rig
        .clipboard
        .read(next.generation, &[Format::Text], Limits::default());
    assert_eq!(got, Ok(ClipData::text("meanwhile")));
}

/// Asking for anything would hang here, and with Universal Clipboard it would
/// fetch from the other device.
#[test]
fn nothing_is_read_that_must_stay_here() {
    let (mut rig, events) = MacRig::heard(20);
    let first = rig.helper();
    for marker in [
        "com.apple.is-remote-clipboard",
        "org.nspasteboard.ConcealedType",
        "org.nspasteboard.TransientType",
        "org.nspasteboard.AutoGeneratedType",
    ] {
        rig.promises(&[marker, SOURCE, CLIP_ID, TEXT]);
        let start = Instant::now();
        let s = changed(&events);
        assert_ne!(s.flags, Flags::default(), "{marker}");
        assert_eq!(s.own_clip, None);
        assert_eq!(rig.read(&s), Err(ReadError::Gone), "{marker}");
        // Would like to know whether that is this very clip.
        let old = Generation(u64::MAX);
        let late = rig.clipboard.write(&ClipData::text("x"), ID, old);
        assert_eq!(late, Ok(WriteOutcome::Superseded));
        assert!(
            start.elapsed() < ms(1500),
            "{marker}: {:?}",
            start.elapsed()
        );
        assert_eq!(rig.helper(), first, "{marker}");
        rig.app.die();
    }
}

#[test]
fn nothing_is_read_without_access() {
    for access in [Access::NeedsUser, Access::Denied] {
        let mut rig = MacRig::new(access);
        let events = rig.hear();
        let first = rig.helper();
        rig.promises(&[SOURCE, CLIP_ID, TEXT]);
        let start = Instant::now();
        let s = changed(&events);
        assert_eq!(s.own_clip, None);
        assert_eq!(rig.read(&s), Err(ReadError::Denied));
        let old = Generation(u64::MAX);
        let late = rig.clipboard.write(&ClipData::text("x"), ID, old);
        assert_eq!(late, Ok(WriteOutcome::Superseded));
        assert!(start.elapsed() < ms(1500), "{:?}", start.elapsed());
        assert_eq!(rig.helper(), first);
    }
}

/// Password managers don't always add it at once. After the read it is too
/// late, but not before.
#[test]
fn a_marker_that_comes_after_the_text() {
    let (mut rig, events) = MacRig::heard(20);
    for marker in [
        "org.nspasteboard.ConcealedType",
        "org.nspasteboard.TransientType",
    ] {
        let what = vec![(TEXT.into(), text("hunter2")), (marker.into(), text(""))];
        rig.app.begin(&Act::CopyInSteps { step_ms: 150, what });
        let s = changed(&events);
        assert_eq!(s.flags, Flags::default());
        rig.app.finish();
        assert_eq!(rig.read(&s), Err(ReadError::Gone));
    }
    // While it is being read.
    let mark = Some("org.nspasteboard.ConcealedType".into());
    rig.app.act(Act::Promise {
        names: vec![TEXT.into()],
        after_ms: Some(400),
        mark,
    });
    let s = changed(&events);
    assert_eq!(s.flags, Flags::default());
    assert_eq!(rig.read(&s), Err(ReadError::Gone));
}

#[test]
fn a_copy_during_a_read_is_noticed() {
    let (mut rig, events) = MacRig::heard(20);
    let mut second = rig.app.beside();
    for _ in 0..3 {
        rig.promise(Some(ms(400)));
        let s = changed(&events);
        std::thread::scope(|scope| {
            let read = scope.spawn(|| rig.read(&s));
            std::thread::sleep(ms(100));
            second.copy_text("newer");
            assert_eq!(read.join().unwrap(), Err(ReadError::Changed));
        });
        let s = changed(&events);
        assert_eq!(rig.read(&s), Ok(ClipData::text("newer")));
    }
}

#[test]
fn a_read_that_yields_nothing_is_tried_again() {
    let copies = [
        (TEXT, Content::Text("x".into())),
        (
            "public.png",
            Content::Noise {
                bytes: 1000,
                seed: 1,
            },
        ),
    ];
    for (kind, content) in copies {
        let world = World {
            nothing_at_first: 3,
            ..World::default()
        };
        let mut rig = MacRig::inside(world, Some(20));
        let events = rig.hear();
        rig.app.copy(&[(kind, content)]);
        let s = changed(&events);
        let got = rig
            .clipboard
            .read(s.generation, &s.formats, Limits::default())
            .unwrap();
        assert_eq!(got.parts.len(), 1, "{kind}");
    }
    // But not for ever.
    let mut rig = MacRig::inside(
        World {
            nothing_at_first: 1000,
            ..World::default()
        },
        Some(20),
    );
    let events = rig.hear();
    rig.app.copy_text("x");
    let s = changed(&events);
    let start = Instant::now();
    assert_eq!(rig.read(&s), Err(ReadError::Gone));
    assert!(start.elapsed() < ms(1000), "{:?}", start.elapsed());
}
