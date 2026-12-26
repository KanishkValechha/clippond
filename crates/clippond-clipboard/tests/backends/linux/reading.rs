//! Reading from apps that are slow, stuck or replaced, while life goes on.

use super::*;

#[test]
fn life_goes_on_during_a_stuck_read() {
    if has_run_elsewhere() {
        return;
    }
    let (mut rig, events, _) = LinuxRig::heard();
    rig.promise_for_ever(&[names::TEXT]);
    let s = changed(&events);
    let mut second = rig.app.beside();
    std::thread::scope(|scope| {
        let read = scope.spawn(|| (rig.read_text(&s), Instant::now()));
        std::thread::sleep(ms(100));
        let start = Instant::now();
        second.copy_text("meanwhile");
        let next = changed(&events);
        assert!(start.elapsed() < ms(100), "{:?}", start.elapsed());
        // It ends the read as well, as nobody needs it now.
        let (got, ended) = read.join().unwrap();
        assert_eq!(got, Err(ReadError::Changed));
        assert!(ended < start + ms(100));
        assert_eq!(rig.read_text(&next), Ok(ClipData::text("meanwhile")));
    });
}

#[test]
fn a_write_does_not_wait_for_a_stuck_read() {
    if has_run_elsewhere() {
        return;
    }
    let (mut rig, events, _) = LinuxRig::heard();
    rig.promise_for_ever(&[names::TEXT]);
    let s = changed(&events);
    std::thread::scope(|scope| {
        let read = scope.spawn(|| rig.read_text(&s));
        std::thread::sleep(ms(100));
        let start = Instant::now();
        rig.write(&ClipData::text("ours"), &s);
        assert!(start.elapsed() < ms(100), "{:?}", start.elapsed());
        assert_eq!(read.join().unwrap(), Err(ReadError::Changed));
    });
    assert!(rig.app.beside().act(await_text("ours")).well);
}

fn await_text(text: &str) -> Act {
    Act::AwaitText {
        text: text.into(),
        within_ms: 1000,
    }
}

#[test]
fn a_pause_ends_a_read() {
    if has_run_elsewhere() {
        return;
    }
    let (mut rig, events, _) = LinuxRig::heard();
    rig.promise_for_ever(&[names::TEXT]);
    let s = changed(&events);
    std::thread::scope(|scope| {
        let read = scope.spawn(|| rig.read_text(&s));
        std::thread::sleep(ms(100));
        let start = Instant::now();
        rig.clipboard.set_activity(Activity::Paused);
        assert_eq!(read.join().unwrap(), Err(ReadError::Changed));
        assert!(start.elapsed() < ms(100), "{:?}", start.elapsed());
    });
}

/// What has arrived by then looks like a whole clip.
#[test]
fn an_app_that_dies_half_way() {
    if has_run_elsewhere() {
        return;
    }
    let (mut rig, events, _) = LinuxRig::heard();
    for round in 0..5 {
        let bytes = 200 << 20;
        rig.app
            .copy(&[(names::PNG, Content::Noise { bytes, seed: 1 })]);
        let s = changed(&events);
        std::thread::scope(|scope| {
            let limits = Limits {
                max_bytes: 300 << 20,
                timeout: ms(5000),
            };
            let clipboard = &rig.clipboard;
            let read = scope.spawn(move || clipboard.read(s.generation, &[Format::Png], limits));
            std::thread::sleep(ms(2 + round));
            rig.app.die();
            let got = read.join().unwrap().map(|d| d.len());
            // It may have been quicker than that.
            assert!(
                matches!(got, Err(ReadError::Changed)) || got == Ok(bytes),
                "{got:?}"
            );
        });
        while let Ok(e) = events.recv_timeout(ms(100)) {
            assert!(matches!(e, Event::Changed(s) if s.empty));
        }
    }
}
