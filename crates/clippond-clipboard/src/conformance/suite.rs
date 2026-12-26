//! The tests that every backend has to pass.

use super::{
    NewRig, Rig, ms,
    other_app::{fingerprint, noise},
};
use crate::*;
use std::{
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    time::Instant,
};

struct Ears(Receiver<Event>);

const SOON: Duration = Duration::from_secs(5);

/// Long enough for anything that is on its way.
const QUIET: Duration = ms(400);

impl Ears {
    fn on(c: &dyn Clipboard) -> Self {
        let (tell, events) = channel();
        c.subscribe(Box::new(move |e| _ = tell.send(e)));
        Self(events)
    }
    fn next(&self) -> Event {
        self.0.recv_timeout(SOON).expect("something is reported")
    }
    fn current(&self) -> Snapshot {
        match self.next() {
            Event::Current(s) => s,
            other => panic!("not what is there now: {other:?}"),
        }
    }
    /// The next change with these formats. An app that writes in several steps
    /// may be seen half way.
    fn changed_to(&self, formats: &[Format]) -> Snapshot {
        let start = Instant::now();
        while start.elapsed() < SOON {
            match self.next() {
                Event::Changed(s) if s.formats == formats => return s,
                Event::Changed(_) => {}
                other => panic!("not a change: {other:?}"),
            }
        }
        panic!("no change to {formats:?}")
    }
    /// Our own writes may be reported, with our name on them.
    fn nothing_but_ours(&self, ours: Option<ClipId>) {
        loop {
            match self.0.recv_timeout(QUIET) {
                Err(RecvTimeoutError::Timeout) => return,
                Ok(Event::Changed(s)) if ours.is_some() && s.own_clip == ours => {}
                other => panic!("unexpected: {other:?}"),
            }
        }
    }
}

pub(super) fn sizes(d: &ClipData) -> Vec<(Format, u64)> {
    let mut d = d.clone();
    normalise(&mut d);
    d.parts.iter().map(|(f, b)| (*f, fingerprint(b))).collect()
}

fn read(c: &dyn Clipboard, at: Generation) -> Result<ClipData, ReadError> {
    let all = [Format::Text, Format::Html, Format::Rtf, Format::Png];
    c.read(at, &all, Limits::default())
}

const ID: ClipId = ClipId([7; 16]);

/// Runs everything, each on a clipboard of its own.
pub fn run(new: NewRig) {
    type Scenario = fn(NewRig);
    let all: &[(&str, Scenario)] = &[
        ("begins with what is there", begins_with_what_is_there),
        ("copies are reported and read", copies_are_reported_and_read),
        ("markers", markers),
        ("files", files),
        ("an app that clears first", an_app_that_clears_first),
        ("only the newest can be read", only_the_newest_can_be_read),
        ("too large", too_large),
        ("addresses", addresses),
        ("writes", writes),
        ("a late write is refused", a_late_write_is_refused),
        ("pauses", pauses),
        ("slow and silent apps", slow_and_silent_apps),
        ("an app that died", an_app_that_died),
        ("rewriting", rewriting),
        ("restricted", restricted),
    ];
    for (name, test) in all {
        let start = Instant::now();
        test(new);
        println!("{name}: ok, {:.1} s", start.elapsed().as_secs_f64());
    }
}

fn allowed(new: NewRig) -> Box<dyn Rig> {
    new(Access::Allowed)
}

fn begins_with_what_is_there(new: NewRig) {
    let rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    let s = ears.current();
    assert!(s.formats.is_empty() && s.empty);
    ears.nothing_but_ours(None);

    let mut rig = allowed(new);
    let data = ClipData::text("from before");
    rig.copy(&data);
    let ears = Ears::on(rig.clipboard());
    let s = ears.current();
    assert_eq!((&s.formats[..], s.own_clip), (&[Format::Text][..], None));
    assert!(!s.empty);
    assert_eq!(read(rig.clipboard(), s.generation), Ok(data));
    ears.nothing_but_ours(None);
}

fn copies_are_reported_and_read(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    let first = ears.current().generation;
    // The order is the app's own, and says what it thinks matters most.
    let data = ClipData::default()
        .with(Format::Html, "<b>ü</b>")
        .with(Format::Text, "ü\r\n ")
        .with(Format::Png, noise(3 << 20, 1))
        .with(Format::Rtf, "{\\rtf1 x}");
    rig.copy(&data);
    let s = ears.changed_to(&[Format::Html, Format::Text, Format::Png, Format::Rtf]);
    assert_ne!(s.generation, first);
    assert_eq!((s.flags, s.own_clip), (Flags::default(), None));
    assert!(s.age_at_most < ms(1500), "{:?}", s.age_at_most);
    let c = rig.clipboard();
    let all = read(c, s.generation).unwrap();
    for (f, b) in &data.parts {
        assert!(all.get(*f) == Some(b), "{f:?} was changed on the way");
    }
    let one = c
        .read(s.generation, &[Format::Text], Limits::default())
        .unwrap();
    assert_eq!(one, ClipData::text("ü\r\n "));
    ears.nothing_but_ours(None);

    // The same again is a new copy.
    rig.copy(&data);
    let again = ears.changed_to(&s.formats);
    assert_ne!(again.generation, s.generation);
    let missing = ClipData::text("only text");
    rig.copy(&missing);
    let s = ears.changed_to(&[Format::Text]);
    let gone = rig
        .clipboard()
        .read(s.generation, &[Format::Png], Limits::default());
    assert_eq!(gone, Err(ReadError::Gone));
    assert_eq!(read(rig.clipboard(), s.generation), Ok(missing));
}

fn markers(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    ears.current();
    let known = rig.markers();
    assert!(known.concealed, "passwords have to be told apart anywhere");
    let none = Flags::default();
    for flags in [
        Flags {
            concealed: true,
            ..none
        },
        Flags {
            transient: true,
            ..none
        },
        Flags {
            auto_generated: true,
            ..none
        },
        Flags {
            apple_remote: true,
            ..none
        },
        Flags {
            concealed: true,
            transient: true,
            ..none
        },
        none,
    ] {
        let unknown = flags.transient && !known.transient
            || flags.auto_generated && !known.auto_generated
            || flags.apple_remote && !known.apple_remote;
        if unknown {
            continue;
        }
        rig.copy_after(Duration::ZERO, &ClipData::text("x"), flags);
        assert_eq!(ears.changed_to(&[Format::Text]).flags, flags);
    }
}

fn files(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    ears.current();
    rig.copy(&ClipData::default().with(Format::Files, "/tmp/a file"));
    let s = ears.changed_to(&[Format::Files]);
    // The path means nothing elsewhere.
    assert_eq!(read(rig.clipboard(), s.generation), Err(ReadError::Gone));
}

fn an_app_that_clears_first(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    ears.current();
    for (i, gap) in [30, 30, 30, 5, 120, 300].into_iter().enumerate() {
        let data = ClipData::text(format!("after {gap} ms, {i}"));
        rig.copy_after(ms(gap), &data, Flags::default());
        let s = ears.changed_to(&[Format::Text]);
        assert_eq!(read(rig.clipboard(), s.generation), Ok(data));
    }
}

fn only_the_newest_can_be_read(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    ears.current();
    rig.copy(&ClipData::text("a"));
    let a = ears.changed_to(&[Format::Text]).generation;
    rig.copy(&ClipData::text("b"));
    assert_eq!(read(rig.clipboard(), a), Err(ReadError::Changed));
    let b = ears.changed_to(&[Format::Text]).generation;
    assert_eq!(read(rig.clipboard(), b), Ok(ClipData::text("b")));
    // However fast they come, the last is never lost.
    for i in 0..50 {
        rig.copy(&ClipData::text(format!("{i}")));
    }
    let mut last = b;
    while let Ok(e) = ears.0.recv_timeout(QUIET) {
        if let Event::Changed(s) = e {
            last = s.generation;
        }
    }
    assert_eq!(read(rig.clipboard(), last), Ok(ClipData::text("49")));
}

fn too_large(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    ears.current();
    let data = ClipData::png(noise(5 << 20, 2));
    rig.copy(&data);
    let s = ears.changed_to(&[Format::Png]);
    let limits = |max_bytes| Limits {
        max_bytes,
        ..Limits::default()
    };
    let c = rig.clipboard();
    let read = |max| c.read(s.generation, &[Format::Png], limits(max));
    assert_eq!(read((5 << 20) - 1), Err(ReadError::TooLarge));
    assert!(read(5 << 20) == Ok(data));

    // What matters most is worth having without the rest.
    let data = ClipData::default()
        .with(Format::Rtf, "r".repeat(3000))
        .with(Format::Text, "t".repeat(100))
        .with(Format::Html, "h".repeat(1000));
    rig.copy(&data);
    let s = ears.changed_to(&[Format::Rtf, Format::Text, Format::Html]);
    let c = rig.clipboard();
    let read = |want: &[Format], max| {
        let data = c.read(s.generation, want, limits(max))?;
        Ok(data.parts.iter().map(|(f, _)| *f).collect::<Vec<_>>())
    };
    use Format::*;
    assert_eq!(read(&[Text, Html, Rtf], 4100), Ok(vec![Text, Html, Rtf]));
    assert_eq!(read(&[Text, Html, Rtf], 4099), Ok(vec![Text, Html]));
    assert_eq!(read(&[Text, Rtf, Html], 1100), Ok(vec![Text, Html]));
    assert_eq!(read(&[Text, Html, Rtf], 100), Ok(vec![Text]));
    assert_eq!(read(&[Text, Html, Rtf], 99), Err(ReadError::TooLarge));
}

fn addresses(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    ears.current();
    let data = ClipData::default()
        .with(Format::Url, "https://a.b/")
        .with(Format::Text, "A page");
    rig.copy(&data);
    let s = ears.changed_to(&[Format::Url, Format::Text]);
    let read = |want| rig.clipboard().read(s.generation, want, Limits::default());
    assert_eq!(read(&[Format::Text]), Ok(ClipData::text("A page")));
    assert_eq!(read(&[Format::Url, Format::Text]), Ok(data));
}

fn writes(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    let mut g = ears.current().generation;
    let long = ClipData::png(noise(20 << 20, 3)).with(Format::Text, "x".repeat(200_000));
    let mixed = ClipData::text("https://example.com/a?b=c")
        .with(Format::Html, "<a>ü</a>")
        .with(Format::Rtf, "{\\rtf1 x}");
    for (i, data) in [ClipData::text("short"), long, mixed]
        .into_iter()
        .enumerate()
    {
        let id = ClipId([i as u8 + 1; 16]);
        let outcome = rig.clipboard().write(&data, id, g).unwrap();
        let WriteOutcome::Written(now) = outcome else {
            panic!("{outcome:?}")
        };
        assert_ne!(now, g);
        g = now;
        assert_eq!(rig.contents(), sizes(&data));
        let mut back = read(rig.clipboard(), g).unwrap();
        normalise(&mut back);
        assert_eq!(sizes(&back), sizes(&data));
        ears.nothing_but_ours(Some(id));
    }
}

fn a_late_write_is_refused(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    let mut g = ears.current().generation;
    for i in 0..10 {
        let theirs = ClipData::text(format!("theirs {i}"));
        rig.copy(&theirs);
        let late = rig.clipboard().write(&ClipData::text("ours"), ID, g);
        assert_eq!(late, Ok(WriteOutcome::Superseded));
        // By now we have been told what came before it.
        g = match ears.0.try_recv() {
            Ok(Event::Changed(s)) => s.generation,
            other => panic!("not told first: {other:?}"),
        };
        assert_eq!(rig.contents(), sizes(&theirs));
        assert_eq!(read(rig.clipboard(), g), Ok(theirs));
    }
    let in_time = rig.clipboard().write(&ClipData::text("ours"), ID, g);
    assert!(matches!(in_time, Ok(WriteOutcome::Written(_))));
}

fn pauses(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    ears.current();
    for (again, text) in [(Activity::Active, "a"), (Activity::Background, "b")] {
        rig.clipboard().set_activity(Activity::Paused);
        ears.nothing_but_ours(None);
        rig.copy(&ClipData::text(text));
        ears.nothing_but_ours(None);
        rig.clipboard().set_activity(again);
        let s = ears.current();
        assert_eq!(
            read(rig.clipboard(), s.generation),
            Ok(ClipData::text(text))
        );
        ears.nothing_but_ours(None);
        // Changed or not.
        rig.clipboard().set_activity(Activity::Paused);
        rig.clipboard().set_activity(Activity::Active);
        assert_eq!(ears.current().generation, s.generation);
        ears.nothing_but_ours(None);
    }
    rig.copy(&ClipData::text("c"));
    ears.changed_to(&[Format::Text]);
}

fn slow_and_silent_apps(new: NewRig) {
    let limits = Limits {
        timeout: ms(2000),
        ..Limits::default()
    };
    for (after, answers) in [
        (Some(ms(3000)), false),
        (None, false),
        (Some(ms(300)), true),
    ] {
        let mut rig = allowed(new);
        let ears = Ears::on(rig.clipboard());
        ears.current();
        rig.promise(after);
        let s = ears.changed_to(&[Format::Text]);
        let c = rig.clipboard();
        let start = Instant::now();
        let got = c.read(s.generation, &[Format::Text], limits);
        let took = start.elapsed();
        if answers {
            assert!(got.is_ok_and(|d| d.as_text().is_some()));
            continue;
        }
        assert_eq!(got, Err(ReadError::TimedOut));
        assert!(took < limits.timeout + ms(300), "waited {took:?}");
        // The app may never answer, and what comes in still gets there.
        let start = Instant::now();
        let written = c.write(&ClipData::text("ours"), ID, s.generation);
        assert!(
            matches!(written, Ok(WriteOutcome::Written(_))),
            "{written:?}"
        );
        assert!(
            start.elapsed() < limits.timeout,
            "waited {:?}",
            start.elapsed()
        );
        ears.nothing_but_ours(Some(ID));
    }
}

fn an_app_that_died(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    ears.current();
    rig.promise_and_die();
    let s = ears.changed_to(&[Format::Text]);
    let mut gone = ReadError::Gone;
    if !rig.names_outlive_their_app() {
        assert!(ears.changed_to(&[]).empty);
        gone = ReadError::Changed;
    }
    let start = Instant::now();
    assert_eq!(read(rig.clipboard(), s.generation), Err(gone));
    assert!(start.elapsed() < ms(1000));
}

fn rewriting(new: NewRig) {
    let mut rig = allowed(new);
    let ears = Ears::on(rig.clipboard());
    let g = ears.current().generation;
    let mut wrote = None;
    rig.rewrite_next(&mut |c| wrote = Some(c.write(&ClipData::text("ours"), ID, g)));
    assert!(matches!(wrote, Some(Ok(WriteOutcome::Written(_)))));
    let theirs = loop {
        match ears.next() {
            Event::Changed(s) if s.own_clip == Some(ID) => {}
            Event::Changed(s) => break s,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(theirs.own_clip, None);
    assert_eq!(
        read(rig.clipboard(), theirs.generation),
        Ok(ClipData::text("OURS"))
    );
}

fn restricted(new: NewRig) {
    if !allowed(new).has_restrictions() {
        return;
    }
    for access in [Access::NeedsUser, Access::Denied] {
        let mut rig = new(access.clone());
        let ears = Ears::on(rig.clipboard());
        // It may take a moment to find out.
        let start = Instant::now();
        while rig.clipboard().access() != access {
            assert!(start.elapsed() < SOON);
            std::thread::sleep(ms(1));
        }
        let g = loop {
            match ears.next() {
                Event::Current(s) => break s.generation,
                Event::AccessChanged(a) => assert_eq!(a, access),
                other => panic!("{other:?}"),
            }
        };
        // Copies are noticed and not read.
        rig.copy(&ClipData::text("x"));
        let s = ears.changed_to(&[Format::Text]);
        assert_ne!(s.generation, g);
        assert_eq!(read(rig.clipboard(), s.generation), Err(ReadError::Denied));
        // What comes in is still written.
        let written = rig
            .clipboard()
            .write(&ClipData::text("ours"), ID, s.generation);
        assert!(matches!(written, Ok(WriteOutcome::Written(_))));

        rig.set_access(Access::Allowed);
        rig.copy(&ClipData::text("y"));
        let mut told = false;
        let s = loop {
            match ears.next() {
                Event::AccessChanged(a) => told = a == Access::Allowed,
                Event::Changed(s) if s.own_clip.is_none() => break s,
                Event::Changed(_) => {}
                other => panic!("{other:?}"),
            }
        };
        assert!(told, "access changed and nobody said so");
        assert_eq!(read(rig.clipboard(), s.generation), Ok(ClipData::text("y")));
    }
}
