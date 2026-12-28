//! Handing our clips to apps that take them, or don't.

use super::*;

const PICTURE: usize = 20 << 20;

fn picture() -> ClipData {
    ClipData::png(noise(PICTURE, 3)).with(Format::Text, "beside it")
}

#[test]
fn an_app_that_takes_nothing_delays_nobody() {
    if has_run_elsewhere() {
        return;
    }
    let (mut rig, events, now) = LinuxRig::heard();
    rig.write(&picture(), &now);
    let mine = changed(&events);
    assert_eq!(mine.own_clip, Some(ID));
    let _stuck: Vec<_> = (0..3)
        .map(|_| rig.bystander(&["--take-nothing", names::PNG]))
        .collect();
    let start = Instant::now();
    let whole = (names::PNG.into(), PICTURE, fingerprint(&noise(PICTURE, 3)));
    assert!(rig.app.act(Act::Contents).contents.contains(&whole));
    assert!(start.elapsed() < ms(2000), "{:?}", start.elapsed());
    // Nor the next copy, nor the next write.
    rig.app.copy_text("next");
    let next = changed(&events);
    assert_eq!(rig.read_text(&next), Ok(ClipData::text("next")));
    rig.write(&ClipData::text("ours"), &next);
}

#[test]
fn a_clip_can_be_pasted_again_and_again() {
    if has_run_elsewhere() {
        return;
    }
    let (mut rig, _events, now) = LinuxRig::heard();
    let g = rig.write(&ClipData::text("again"), &now);
    let id = (
        names::CLIP_ID.to_string(),
        32,
        fingerprint(ID.to_hex().as_bytes()),
    );
    let first = rig.app.act(Act::Contents);
    assert!(first.contents.contains(&id));
    // Also while nothing is watched.
    rig.clipboard.set_activity(Activity::Paused);
    for _ in 0..200 {
        let pasted = rig.app.act(Act::Contents);
        assert_eq!(pasted.contents, first.contents);
        assert_eq!(pasted.generation, first.generation);
    }
    let read = rig.clipboard.read(g, &[Format::Text], Limits::default());
    assert_eq!(read, Ok(ClipData::text("again")));
}

/// Many at once, each at its own pace.
#[test]
fn many_apps_paste_at_once() {
    if has_run_elsewhere() {
        return;
    }
    let (mut rig, _events, now) = LinuxRig::heard();
    rig.write(&picture(), &now);
    let mut others: Vec<_> = (0..6).map(|_| rig.app.beside()).collect();
    for app in &mut others {
        app.begin(&Act::Contents);
    }
    let wanted = rig.app.act(Act::Contents).contents;
    assert!(wanted.iter().any(|(_, len, _)| *len == PICTURE));
    for app in &mut others {
        assert_eq!(app.finish().contents, wanted);
    }
}
