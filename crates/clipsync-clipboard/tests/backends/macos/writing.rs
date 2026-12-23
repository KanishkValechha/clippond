//! What we put on the pasteboard, and who wins when somebody copies meanwhile.

use super::*;

#[test]
fn what_we_write_looks_right_to_others() {
    let (mut rig, _events) = MacRig::heard(20);
    let mut write = |data: ClipData| {
        rig.write(&data, ClipId([0xab; 16])).unwrap();
        rig.app.act(conformance::Act::Contents).contents
    };
    let has = |all: &[(String, usize, u64)], name: &str, what: &str| {
        all.iter()
            .any(|(n, _, f)| n == name && *f == fingerprint(what.as_bytes()))
    };
    let c = write(ClipData::text("https://a.b/c").with(Format::Html, "<i>x</i>"));
    assert!(has(&c, "public.url", "https://a.b/c"));
    assert!(has(&c, "public.html", "<meta charset=\"utf-8\"><i>x</i>"));
    assert!(has(&c, "app.clipsync.clip-id", &"ab".repeat(16)));
    assert!(has(&c, "org.nspasteboard.source", "app.clipsync"));
    let c = write(ClipData::text("see https://a.b/c"));
    assert!(!c.iter().any(|(n, ..)| n == "public.url"), "{c:?}");
}

#[test]
fn copying_and_pasting_in_our_own_windows() {
    let (mut rig, events) = MacRig::heard(20);
    for secret in [false, true] {
        rig.clipboard.copy("a link", secret).unwrap();
        // The engine hears of it as of any copy, and keeps a secret one here.
        let s = changed(&events);
        assert_eq!((s.flags.concealed, s.own_clip), (secret, None));
        let there = rig.app.act(conformance::Act::Contents).contents;
        let marked = there
            .iter()
            .any(|(n, ..)| n == "org.nspasteboard.ConcealedType");
        assert_eq!(marked, secret);
        let taken = rig.read(&s);
        assert_eq!(taken.is_ok(), !secret, "{taken:?}");
        assert_eq!(
            rig.clipboard.paste(Limits::default()).as_deref(),
            Ok("a link")
        );
    }
    rig.app.copy(&[("public.png", Content::Text("x".into()))]);
    changed(&events);
    assert_eq!(rig.clipboard.paste(Limits::default()), Err(ReadError::Gone));

    let denied = MacRig::new(Access::Denied);
    assert_eq!(
        denied.clipboard.paste(Limits::default()),
        Err(ReadError::Denied)
    );

    // An app that never hands it over costs two seconds and nothing else.
    rig.promises(&[TEXT]);
    let start = Instant::now();
    assert_eq!(
        rig.clipboard.paste(Limits::default()),
        Err(ReadError::TimedOut)
    );
    assert!(
        (ms(1900)..ms(2600)).contains(&start.elapsed()),
        "{:?}",
        start.elapsed()
    );
    rig.clipboard.copy("again", false).unwrap();
    assert_eq!(
        rig.clipboard.paste(Limits::default()).as_deref(),
        Ok("again")
    );
}

/// The marker is also read to find out whether a write is already done.
#[test]
fn a_late_write_survives_a_marker_that_never_comes() {
    let (mut rig, events) = MacRig::heard(60_000);
    rig.promises(&[CLIP_ID, TEXT]);
    let old = Generation(u64::MAX);
    let late = rig.clipboard.write(&ClipData::text("x"), ID, old);
    assert_eq!(late, Ok(WriteOutcome::Superseded));
    let s = changed(&events);
    assert_eq!((s.formats, s.own_clip), (vec![Format::Text], None));
}

/// As far as other processes can tell, this makes no difference on a private
/// pasteboard. So the call itself is recorded.
#[test]
fn clips_do_not_travel_on_through_universal_clipboard() {
    let mut rig = MacRig::inside(World::default(), Some(20));
    for _ in 0..3 {
        rig.write(&ClipData::text("x"), ID).unwrap();
    }
    let how = std::fs::read_to_string(World::writes(&rig.app.pasteboard)).unwrap();
    assert_eq!(how, "1\n".repeat(3), "not for this computer only");
}

#[test]
fn a_copy_during_our_write_wins() {
    for steal in [Steal::BeforeWriting, Steal::BeforeWritingUnseen] {
        let world = World {
            steal: Some(steal),
            ..World::default()
        };
        let mut rig = MacRig::inside(world, Some(60_000));
        let events = rig.hear();
        let done = rig.write(&ClipData::text("ours"), ID);
        assert_eq!(done, Ok(WriteOutcome::Superseded), "{steal:?}");
        // Told before the answer came.
        let Ok(Event::Changed(s)) = events.try_recv() else {
            panic!("nobody was told")
        };
        assert_eq!(rig.read(&s), Ok(ClipData::text("stolen")));
        assert_eq!(rig.text(), Some(fingerprint(b"stolen")));
        assert_eq!(rig.clipboard.covered_copies(), 0);
    }
}

/// Too early to win and too late to be spared. Then ours is better than an
/// empty clipboard, and somebody should know.
#[test]
fn a_copy_right_before_our_write_is_counted_as_lost() {
    let steal = Some(Steal::BeforeClearing);
    let mut rig = MacRig::inside(
        World {
            steal,
            ..World::default()
        },
        Some(60_000),
    );
    let _events = rig.hear();
    for _ in 0..2 {
        let done = rig.write(&ClipData::text("ours"), ID);
        assert!(matches!(done, Ok(WriteOutcome::Written(_))), "{done:?}");
        assert_eq!(rig.text(), Some(fingerprint(b"ours")));
        assert_eq!(rig.clipboard.covered_copies(), 1);
    }
}
