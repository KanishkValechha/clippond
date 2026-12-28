//! Passwords, our own old clips, files and links: what has to be known before
//! anybody hears of a copy.

use super::*;

#[test]
fn a_password_is_known_before_anybody_hears_of_it() {
    if has_run_elsewhere() {
        return;
    }
    let (mut rig, events, _) = LinuxRig::heard();
    for (hint, secret) in [
        ("secret", true),
        ("secret\0", true),
        // From an app that died half way.
        ("secr", true),
        ("", true),
        ("public", false),
    ] {
        rig.app
            .copy(&[(names::TEXT, text("x")), (names::PASSWORD_HINT, text(hint))]);
        let s = changed(&events);
        assert_eq!(s.flags.concealed, secret, "{hint:?}");
        let got = rig.read_text(&s);
        assert_eq!(got.is_err(), secret, "{hint:?}: {got:?}");
    }
    // The user may paste it all the same, in our own window.
    rig.app.copy(&[
        (names::TEXT, text("hunter2")),
        (names::PASSWORD_HINT, text("secret")),
    ]);
    assert!(changed(&events).flags.concealed);
    let pasted = rig.clipboard.paste(Limits::default());
    assert_eq!(pasted.as_deref(), Ok("hunter2"));
}

#[test]
fn a_hint_that_never_comes_counts_as_a_password() {
    if has_run_elsewhere() {
        return;
    }
    let (mut rig, events, _) = LinuxRig::heard();
    rig.promise_for_ever(&[names::PASSWORD_HINT, names::TEXT]);
    let start = Instant::now();
    let s = changed(&events);
    assert!(s.flags.concealed);
    assert!(start.elapsed() < ms(1500), "{:?}", start.elapsed());
    assert_eq!(rig.read_text(&s), Err(ReadError::Gone));

    // Meanwhile a write is too late, and what it hears first is that copy.
    rig.promise_for_ever(&[names::PASSWORD_HINT, names::TEXT]);
    let late = rig
        .clipboard
        .write(&ClipData::text("ours"), ID, s.generation);
    assert_eq!(late, Ok(WriteOutcome::Superseded));
    assert!(matches!(events.try_recv(), Ok(Event::Changed(s)) if s.flags.concealed));

    // Whatever is copied next is told at once.
    rig.promise_for_ever(&[names::PASSWORD_HINT, names::TEXT]);
    std::thread::sleep(ms(100));
    let start = Instant::now();
    rig.app.copy_text("next");
    let s = changed(&events);
    assert!(start.elapsed() < ms(500), "{:?}", start.elapsed());
    assert_eq!(rig.read_text(&s), Ok(ClipData::text("next")));
}

/// Apps that say it in a way that could be read as "no password".
#[test]
fn a_hint_that_is_not_clear_counts_as_a_password() {
    if has_run_elsewhere() {
        return;
    }
    let (mut rig, events, _) = LinuxRig::heard();
    let long = format!("public{}", " ".repeat(70 << 10));
    let other_name = names::PASSWORD_HINT.to_lowercase();
    for hints in [
        vec![(names::PASSWORD_HINT, long.as_str())],
        vec![(names::PASSWORD_HINT, "secret"), (&other_name, "public")],
        vec![(names::PASSWORD_HINT, "public"), (&other_name, "secret")],
    ] {
        let mut what: Vec<_> = hints.iter().map(|(n, s)| (*n, text(s))).collect();
        what.push((names::TEXT, text("x")));
        rig.app.copy(&what);
        assert!(changed(&events).flags.concealed, "{} hints", hints.len());
    }
}

/// Only so many are kept, and the one that is left out may be the hint.
#[test]
fn a_copy_with_endless_names_is_nothing_we_know() {
    if has_run_elsewhere() {
        return;
    }
    let (mut rig, events, _) = LinuxRig::heard();
    let mut all = vec![names::TEXT.to_string()];
    all.extend((0..5000).map(|i| format!("application/x-number-{i}")));
    all.push(names::PASSWORD_HINT.into());
    let all: Vec<_> = all.iter().map(String::as_str).collect();
    rig.promise_for_ever(&all);
    let s = changed(&events);
    assert!(s.formats.is_empty() && !s.empty);
    rig.app.copy_text("next");
    let s = changed(&events);
    assert_eq!(rig.read_text(&s), Ok(ClipData::text("next")));
}

#[test]
fn a_copy_during_the_first_look_is_new() {
    if has_run_elsewhere() {
        return;
    }
    let mut rig = LinuxRig::new();
    rig.promise_for_ever(&[names::PASSWORD_HINT, names::TEXT]);
    let (tell, events) = mpsc::channel();
    rig.clipboard.subscribe(Box::new(move |e| _ = tell.send(e)));
    std::thread::sleep(ms(100));
    rig.app.copy_text("new");
    let first = events.recv_timeout(ms(5000));
    let Ok(Event::Current(old)) = first else {
        panic!("{first:?}")
    };
    assert!(old.flags.concealed);
    let new = changed(&events);
    assert_eq!(rig.read_text(&new), Ok(ClipData::text("new")));
}

#[test]
fn what_the_user_copies_in_our_window() {
    if has_run_elsewhere() {
        return;
    }
    let (mut rig, events, _) = LinuxRig::heard();
    for secret in [false, true] {
        rig.clipboard.copy("by hand", secret).unwrap();
        let s = changed(&events);
        assert_eq!((s.flags.concealed, s.own_clip), (secret, None));
        assert_eq!(rig.read_text(&s).is_ok(), !secret);
        let found = rig.app.act(Act::Contents).contents;
        let hint = found.iter().find(|(n, ..)| n == names::PASSWORD_HINT);
        assert_eq!(hint.is_some(), secret);
        // Whatever a program calls text, there it is.
        for name in ["text/plain", names::TEXT, "UTF8_STRING", "STRING", "TEXT"] {
            let all = (name.to_string(), 7, fingerprint(b"by hand"));
            assert!(found.contains(&all), "{name}");
        }
        assert_eq!(
            rig.clipboard.paste(Limits::default()).as_deref(),
            Ok("by hand")
        );
    }
}

/// As a clipboard manager may put it back after we were gone.
#[test]
fn an_old_clip_of_ours_is_recognised() {
    if has_run_elsewhere() {
        return;
    }
    let (mut rig, events, now) = LinuxRig::heard();
    let marker = |s: &str| (names::CLIP_ID, Content::Text(s.into()));
    rig.app
        .copy(&[(names::TEXT, text("x")), marker(&"07".repeat(16))]);
    assert_eq!(changed(&events).own_clip, Some(ClipId([7; 16])));
    rig.app
        .copy(&[(names::TEXT, text("x")), marker("nonsense")]);
    assert_eq!(changed(&events).own_clip, None);

    // Ours is known without asking.
    let late = rig
        .clipboard
        .write(&ClipData::text("x"), ID, now.generation);
    assert_eq!(late, Ok(WriteOutcome::Superseded));
}

#[test]
fn files_and_links_are_told_apart() {
    if has_run_elsewhere() {
        return;
    }
    let (mut rig, events, _) = LinuxRig::heard();
    let list = |s: &str| (names::URI_LIST, Content::Text(s.into()));
    let gnome = ("x-special/gnome-copied-files", text("copy\nfile:///x"));
    for (what, formats) in [
        (vec![list("file:///x\r\n")], vec![Format::Files]),
        (vec![list("https://a.b/\r\n")], vec![Format::Url]),
        (
            vec![list("https://a.b/\r\n"), (names::TEXT, text("A page"))],
            vec![Format::Text, Format::Url],
        ),
        (vec![list("https://a.b/\r\nhttps://c.d/\r\n")], vec![]),
        (vec![gnome, list("file:///x\r\n")], vec![Format::Files]),
    ] {
        rig.app.copy(&what);
        let s = changed(&events);
        assert_eq!(s.formats, formats, "{what:?}");
        assert!(!s.empty);
        if formats.contains(&Format::Url) {
            let read = rig
                .clipboard
                .read(s.generation, &[Format::Url], Limits::default());
            let address = ClipData::default().with(Format::Url, "https://a.b/");
            assert_eq!(read, Ok(address));
        }
    }
    // One that doesn't answer stays here, like files.
    rig.promise_for_ever(&[names::URI_LIST]);
    assert_eq!(changed(&events).formats, [Format::Files]);
}

#[test]
fn text_that_is_only_highlighted_is_no_copy() {
    if has_run_elsewhere() {
        return;
    }
    let (mut rig, events, _) = LinuxRig::heard();
    let _app = rig.bystander(&["--select"]);
    silent(&events, ms(300));
    rig.app.copy_text("copied");
    let s = changed(&events);
    assert_eq!(rig.read_text(&s), Ok(ClipData::text("copied")));
}
