//! Images that have to be converted first.

use super::*;

#[test]
fn an_image_that_is_only_tiff() {
    let (mut rig, events) = MacRig::heard(20);
    let tiff = Content::Tiff {
        width: 640,
        height: 400,
    };
    rig.app.copy(&[("public.tiff", tiff)]);
    let s = changed(&events);
    assert_eq!(s.formats, [Format::Png]);
    let got = rig
        .clipboard
        .read(s.generation, &[Format::Png], Limits::default())
        .unwrap();
    assert_eq!(png_size(got.get(Format::Png).unwrap()), Some((640, 400)));
    // Not an image at all.
    rig.app.copy(&[(
        "public.tiff",
        Content::Noise {
            bytes: 1000,
            seed: 1,
        },
    )]);
    let s = changed(&events);
    let got = rig
        .clipboard
        .read(s.generation, &[Format::Png], Limits::default());
    assert_eq!(got, Err(ReadError::Gone));
    // A real PNG wins.
    let png = Content::Noise {
        bytes: 1000,
        seed: 2,
    };
    let tiff = Content::Tiff {
        width: 64,
        height: 40,
    };
    rig.app.copy(&[("public.tiff", tiff), ("public.png", png)]);
    let s = changed(&events);
    let got = rig
        .clipboard
        .read(s.generation, &[Format::Png], Limits::default())
        .unwrap();
    assert!(got.get(Format::Png).unwrap()[..] == noise(1000, 2));
}

/// A copied picture, and a helper that does `first` before it converts one.
fn slow_picture(first: &str) -> (MacRig, mpsc::Receiver<Event>, Generation, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let name = unique_name();
    let helper = std::env::temp_dir().join(format!("{name}.helper"));
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = --tiff-to-png ]; then {first}; fi\nexec '{HELPER}' \"$@\"\n"
    );
    std::fs::write(&helper, script).unwrap();
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();
    let app = OtherApp::start(Path::new(OTHER_APP), &name);
    let options = Options {
        helper: helper.clone(),
        ..options(&name, 20)
    };
    let clipboard = MacClipboard::start(options).unwrap();
    let mut rig = MacRig {
        clipboard,
        app,
        world: None,
    };
    let events = rig.hear();
    rig.app.copy(&[(
        "public.tiff",
        Content::Tiff {
            width: 64,
            height: 40,
        },
    )]);
    let at = changed(&events).generation;
    (rig, events, at, helper)
}

#[test]
fn a_picture_may_take_longer_to_convert_than_an_app_to_answer() {
    let (rig, _events, at, helper) = slow_picture("sleep 3");
    let got = rig
        .clipboard
        .read(at, &[Format::Png], Limits::default())
        .unwrap();
    assert_eq!(png_size(got.get(Format::Png).unwrap()), Some((64, 40)));
    std::fs::remove_file(helper).unwrap();
}

#[test]
fn a_picture_that_takes_too_long_is_no_missing_picture() {
    let (rig, _events, at, helper) = slow_picture("exec sleep 30");
    let start = Instant::now();
    let limits = Limits {
        timeout: ms(500),
        ..Limits::default()
    };
    assert_eq!(
        rig.clipboard.read(at, &[Format::Png], limits),
        Err(ReadError::TimedOut)
    );
    assert!(start.elapsed() < ms(5000), "{:?}", start.elapsed());
    std::fs::remove_file(helper).unwrap();
}

#[test]
fn a_pause_does_not_wait_for_a_picture() {
    let (rig, _events, at, helper) = slow_picture("exec sleep 30");
    std::thread::scope(|scope| {
        let read = || rig.clipboard.read(at, &[Format::Png], Limits::default());
        let read = scope.spawn(move || (read(), Instant::now()));
        std::thread::sleep(ms(500));
        assert!(!read.is_finished());
        let paused = Instant::now();
        rig.clipboard.set_activity(Activity::Paused);
        let (got, ended) = read.join().unwrap();
        assert_eq!(got, Err(ReadError::Changed));
        assert!(ended - paused < ms(1500), "{:?}", ended - paused);
    });
    std::fs::remove_file(helper).unwrap();
}

#[test]
fn a_newer_copy_does_not_wait_for_an_older_picture() {
    let (mut rig, events, at, helper) = slow_picture("exec sleep 30");
    std::thread::scope(|scope| {
        let clipboard = &rig.clipboard;
        let read = scope.spawn(move || {
            let got = clipboard.read(at, &[Format::Png], Limits::default());
            (got, Instant::now())
        });
        std::thread::sleep(ms(500));
        assert!(!read.is_finished());
        let copied = Instant::now();
        rig.app.copy_text("newer");
        let (got, ended) = read.join().unwrap();
        assert_eq!(got, Err(ReadError::Changed));
        assert!(ended - copied < ms(1500), "{:?}", ended - copied);
    });
    let s = changed(&events);
    assert_eq!(rig.read(&s).unwrap().as_text(), Some("newer"));
    std::fs::remove_file(helper).unwrap();
}
