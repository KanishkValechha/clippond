//! When it looks, and what it makes of a copy that is not finished.

use super::*;

use clippond_clipboard::{
    conformance::{Act, OtherApp, Rig, World, unique_name},
    macos::{MacClipboard, Options, now},
    *,
};

use std::{
    path::Path,
    sync::{Mutex, mpsc},
    time::{Duration, Instant},
};

#[test]
fn a_copy_nobody_looked_at_for_long_has_its_age() {
    let (mut rig, events) = MacRig::heard(2500);
    std::thread::sleep(ms(200));
    rig.app.copy_text("x");
    let copied = now();
    let s = changed(&events);
    let age = (now() - copied).saturating_sub(ms(50));
    assert!(
        s.age_at_most >= age,
        "{:?} is less than {age:?}",
        s.age_at_most
    );
    assert!(s.age_at_most < ms(3000), "{:?}", s.age_at_most);
}

/// Without a fixed interval it goes by the real keyboard and mouse, and by
/// whether the screen is locked. Either way the first look comes at once.
#[test]
fn by_itself_it_says_what_is_there() {
    let name = unique_name();
    let mut app = OtherApp::start(Path::new(OTHER_APP), &name);
    app.copy_text("x");
    let c = MacClipboard::start(Options {
        every: None,
        ..options(&name, 0)
    })
    .unwrap();
    let (tell, events) = mpsc::channel();
    c.subscribe(Box::new(move |e| _ = tell.send(e)));
    match events.recv_timeout(ms(2000)) {
        Ok(Event::Current(s)) => assert_eq!(s.formats, [Format::Text]),
        other => panic!("{other:?}"),
    }
}

/// The way back once the user has been to System Settings.
#[test]
fn a_change_of_access_is_noticed_without_a_copy() {
    let mut rig = MacRig::every(5000, Access::NeedsUser);
    let (tell, events) = mpsc::channel();
    rig.clipboard.subscribe(Box::new(move |e| _ = tell.send(e)));
    rig.clipboard.watch_access(true);
    while !matches!(events.recv_timeout(ms(3000)), Ok(Event::Current(_))) {}
    for paused in [false, true] {
        if paused {
            rig.clipboard.set_activity(Activity::Paused);
        }
        for access in [Access::Allowed, Access::Denied] {
            rig.set_access(access.clone());
            let told = events.recv_timeout(ms(2000));
            assert_eq!(told, Ok(Event::AccessChanged(access)));
        }
    }
}

fn long_ago() -> World {
    World {
        moved: Some(Duration::ZERO),
        pressed: Some(Duration::ZERO),
        clicked: Some(Duration::ZERO),
        ..World::default()
    }
}

#[test]
fn nobody_looks_while_nobody_is_there() {
    let mut rig = MacRig::inside(
        World {
            away: true,
            ..long_ago()
        },
        None,
    );
    let events = rig.hear();
    let helper = rig.helper();
    rig.app.copy_text("x");
    // It says nothing for longer than a helper that looks may.
    silent(&events, ms(7000));
    assert_eq!(rig.helper(), helper, "replaced for its silence");
    rig.change(|w| w.away = false);
    rig.post("NSWorkspaceDidWakeNotification");
    let s = changed(&events);
    assert!(s.age_at_most >= ms(6900), "{:?}", s.age_at_most);
}

#[test]
fn the_system_says_when_somebody_leaves_and_returns() {
    // With somebody at the keyboard, nothing else would make it stop.
    let mut rig = MacRig::inside(World::default(), None);
    let events = rig.hear();
    for (gone, back) in [
        ("com.apple.screenIsLocked", "com.apple.screenIsUnlocked"),
        (
            "NSWorkspaceWillSleepNotification",
            "NSWorkspaceDidWakeNotification",
        ),
        (
            "NSWorkspaceScreensDidSleepNotification",
            "NSWorkspaceScreensDidWakeNotification",
        ),
        (
            "NSWorkspaceSessionDidResignActiveNotification",
            "NSWorkspaceSessionDidBecomeActiveNotification",
        ),
    ] {
        rig.post(gone);
        std::thread::sleep(ms(300));
        rig.app.copy_text("x");
        silent(&events, ms(700));
        rig.post(back);
        changed(&events);
    }
}

#[test]
fn a_switch_between_apps_brings_a_look_forward() {
    // By itself it looks once a second.
    let mut rig = MacRig::inside(long_ago(), None);
    let events = rig.hear();
    for _ in 0..8 {
        rig.app.copy_text("x");
        rig.post("NSWorkspaceDidActivateApplicationNotification");
        let start = Instant::now();
        changed(&events);
        assert!(start.elapsed() < ms(400), "{:?}", start.elapsed());
        std::thread::sleep(ms(100));
    }
}

#[test]
fn formats_that_come_one_by_one_are_reported_together() {
    let (mut rig, events) = MacRig::heard(5);
    let mut good = 0;
    for _ in 0..50 {
        let names = [TEXT, "public.html", "public.rtf"];
        let what = names.map(|n| (n.to_string(), text("x"))).into();
        let did = rig.app.act(Act::CopyInSteps { step_ms: 5, what });
        // On a busy computer the app itself can fall asleep in between. Up to
        // here, no single step took the 20 ms after which it seems done.
        if did.done_ns - did.began_ns > 30_000_000 {
            while events.recv_timeout(ms(300)).is_ok() {}
            continue;
        }
        assert_eq!(
            changed(&events).formats,
            [Format::Text, Format::Html, Format::Rtf]
        );
        silent(&events, ms(50));
        good += 1;
        if good == 10 {
            return;
        }
    }
    panic!("the computer is too busy to tell, only {good} of 50 copies were quick enough");
}

/// The change number moves when it clears, and never again.
#[test]
fn an_app_that_takes_seconds_to_fill_what_it_cleared() {
    let (mut rig, events) = MacRig::heard(100);
    for gap in [1300, 2600] {
        rig.app.begin(&Act::Copy {
            gap_ms: gap,
            what: vec![(TEXT.into(), text("x"))],
        });
        assert!(changed(&events).formats.is_empty());
        if gap > 2000 {
            // The next helper has to know as well.
            signal(rig.helper(), libc::SIGKILL);
        }
        let s = changed(&events);
        rig.app.finish();
        assert_eq!(s.formats, [Format::Text]);
        assert_eq!(rig.read(&s), Ok(ClipData::text("x")));
        silent(&events, ms(300));
    }
}

fn found(rig: &MacRig, events: &mpsc::Receiver<Event>) -> Snapshot {
    rig.clipboard.set_activity(Activity::Active);
    match events.recv_timeout(ms(5000)) {
        Ok(Event::Current(s)) => s,
        other => panic!("{other:?}"),
    }
}

/// Only the app that wrote it can paste it, but it is there.
#[test]
fn a_format_we_do_not_know_is_not_nothing() {
    let (mut rig, events) = MacRig::heard(100);
    for (name, there) in [("com.example.layer", true), (TEXT, true), ("", false)] {
        rig.clipboard.set_activity(Activity::Paused);
        match name {
            "" => rig.app.copy(&[]),
            name => rig.app.copy(&[(name, text("x"))]),
        };
        let s = found(&rig, &events);
        assert_eq!((s.empty, s.formats.is_empty()), (!there, name != TEXT));
    }
    // It may also come later, and under the same number.
    rig.app.begin(&Act::Copy {
        gap_ms: 1300,
        what: vec![("com.example.layer".into(), text("x"))],
    });
    let s = changed(&events);
    assert!(s.empty);
    let filled = changed(&events);
    rig.app.finish();
    assert!(!filled.empty && filled.formats.is_empty());
    assert_eq!(filled.generation, s.generation);
    silent(&events, ms(1200));
}

/// Watching begins between the moment when an app clears the clipboard and
/// the moment when it writes.
#[test]
fn the_first_look_waits_a_little_for_an_app_that_is_copying() {
    let (mut rig, events) = MacRig::heard(100);
    let mut good = 0;
    for _ in 0..50 {
        rig.clipboard.set_activity(Activity::Paused);
        rig.app.copy(&[]);
        rig.app.begin(&Act::Copy {
            gap_ms: 50,
            what: vec![(TEXT.into(), text("x"))],
        });
        std::thread::sleep(ms(10));
        let s = found(&rig, &events);
        let did = rig.app.finish();
        // A busy computer can take longer over it than anybody waits.
        if did.done_ns - did.began_ns > 70_000_000 {
            while events.recv_timeout(ms(300)).is_ok() {}
            continue;
        }
        assert_eq!(s.formats, [Format::Text]);
        good += 1;
        if good == 5 {
            return;
        }
    }
    panic!("the computer is too busy to tell");
}

#[test]
fn a_change_from_before_a_pause_is_kept_back() {
    let mut rig = MacRig::every(20, Access::Allowed);
    let (tell, events) = mpsc::channel();
    let (go_on, wait) = mpsc::channel();
    let wait = Mutex::new(wait);
    rig.clipboard.subscribe(Box::new(move |e| {
        tell.send(e).unwrap();
        let _ = wait.lock().unwrap().recv();
    }));
    assert!(matches!(
        events.recv_timeout(ms(5000)),
        Ok(Event::Current(_))
    ));
    go_on.send(()).unwrap();
    rig.app.copy_text("one");
    changed(&events);
    // Reported by the helper while the sink is still busy with the first.
    rig.app.copy_text("two");
    std::thread::sleep(ms(300));
    rig.clipboard.set_activity(Activity::Paused);
    go_on.send(()).unwrap();
    silent(&events, ms(500));
    rig.clipboard.set_activity(Activity::Active);
    assert!(matches!(
        events.recv_timeout(ms(2000)),
        Ok(Event::Current(_))
    ));
    drop(go_on);
}
