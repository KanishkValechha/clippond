//! Desktops that die, hang or have no clipboard for us. Nothing may wait for
//! them for ever, and nothing may turn in circles.

use super::*;
use std::{
    io::{Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

/// A desktop played by this function.
fn desktop(play: fn(UnixStream)) -> (LinuxClipboard, std::path::PathBuf) {
    let folder = std::env::var("XDG_RUNTIME_DIR").unwrap();
    let socket = Path::new(&folder).join(unique_name().replace('/', "-"));
    let desktop = UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || play(desktop.accept().unwrap().0));
    let clipboard = LinuxClipboard::start(options(socket.to_str().unwrap())).unwrap();
    (clipboard, socket)
}

fn says_that_it_cannot(c: &LinuxClipboard) {
    assert!(matches!(c.access(), Access::Unsupported(why) if why.ends_with('.')));
    let start = Instant::now();
    let (events, now) = hear(c);
    assert!(now.empty && now.own_clip.is_none());
    // Also for whoever begins to listen only now.
    assert_eq!(events.recv(), Ok(Event::AccessChanged(c.access())));
    let read = c.read(now.generation, &[Format::Text], Limits::default());
    assert_eq!(read, Err(ReadError::Gone));
    assert!(c.write(&ClipData::text("x"), ID, now.generation).is_err());
    assert!(c.copy("x", false).is_err());
    assert_eq!(c.paste(Limits::default()), Err(ReadError::Gone));
    c.set_activity(Activity::Paused);
    c.set_activity(Activity::Active);
    assert!(start.elapsed() < ms(500), "{:?}", start.elapsed());
}

/// As on GNOME, which has everything but this.
#[test]
fn a_desktop_without_a_clipboard_for_us() {
    if has_run_elsewhere() {
        return;
    }
    let (clipboard, _) = desktop(|mut client| {
        // It asks for the list and whether that was all.
        let mut asked = [0; 24];
        client.read_exact(&mut asked).unwrap();
        let callback: [u8; 4] = asked[20..].try_into().unwrap();
        let done = [callback, 0x000c_0000u32.to_ne_bytes(), [0; 4]].concat();
        client.write_all(&done).unwrap();
        // Until it hangs up.
        let _ = client.read(&mut [0; 100]);
    });
    says_that_it_cannot(&clipboard);
}

#[test]
fn a_desktop_that_hangs_up() {
    if has_run_elsewhere() {
        return;
    }
    let (clipboard, _) = desktop(drop);
    says_that_it_cannot(&clipboard);
}

#[test]
fn a_desktop_that_says_nothing() {
    if has_run_elsewhere() {
        return;
    }
    let start = Instant::now();
    let (clipboard, _) = desktop(|mut client| {
        let _ = client.read_to_end(&mut Vec::new());
    });
    assert!(start.elapsed() < ms(4000), "{:?}", start.elapsed());
    assert!(matches!(clipboard.access(), Access::Unsupported(_)));
    let start = Instant::now();
    drop(clipboard);
    assert!(start.elapsed() < ms(100), "{:?}", start.elapsed());
}

#[test]
fn the_desktop_dies() {
    if has_run_elsewhere() {
        return;
    }
    let (mut rig, events, _) = LinuxRig::heard();
    rig.promise_for_ever(&[names::TEXT]);
    let s = changed(&events);
    let LinuxRig { clipboard, app } = rig;
    std::thread::scope(|scope| {
        let read = || clipboard.read(s.generation, &[Format::Text], Limits::default());
        let read = scope.spawn(read);
        std::thread::sleep(ms(100));
        // The desktop goes with the app that it was made for.
        drop(app);
        let got = read.join().unwrap();
        assert!(
            matches!(got, Err(ReadError::Changed | ReadError::Gone)),
            "{got:?}"
        );
    });
    let told = loop {
        match events.recv_timeout(ms(1000)).unwrap() {
            Event::AccessChanged(a) => break a,
            Event::Changed(s) => assert!(s.empty),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(told, clipboard.access());
    silent(&events, ms(100));
    says_that_it_cannot(&clipboard);
}

/// Passes on what both sides say, except that the desktop's part can be held up.
/// No files go along, which only pasting would need.
fn on_a_slow_line() -> (LinuxRig, Arc<AtomicBool>) {
    let real = unique_name();
    let app = OtherApp::start(Path::new(OTHER_APP), &real);
    let slow = format!("{real}-slow");
    let line = UnixListener::bind(&slow).unwrap();
    let held = Arc::new(AtomicBool::new(false));
    let (real, hold) = (UnixStream::connect(real).unwrap(), held.clone());
    std::thread::spawn(move || {
        let ours = line.accept().unwrap().0;
        let (mut from_us, mut to_us) = (ours.try_clone().unwrap(), ours);
        let (mut from_desktop, mut to_desktop) = (real.try_clone().unwrap(), real);
        std::thread::spawn(move || std::io::copy(&mut from_us, &mut to_desktop));
        let mut said = [0; 4096];
        while let Ok(n @ 1..) = from_desktop.read(&mut said) {
            while hold.load(Relaxed) {
                std::thread::sleep(ms(5));
            }
            if to_us.write_all(&said[..n]).is_err() {
                break;
            }
        }
    });
    let clipboard = LinuxClipboard::start(options(&slow)).unwrap();
    (LinuxRig { clipboard, app }, held)
}

/// The caller has been told long ago that it failed. By now something newer may
/// be there.
#[test]
fn a_write_that_took_too_long_never_happens() {
    if has_run_elsewhere() {
        return;
    }
    let (LinuxRig { clipboard, mut app }, held) = on_a_slow_line();
    let (events, now) = hear(&clipboard);
    held.store(true, Relaxed);
    let write = || clipboard.write(&ClipData::text("ours"), ID, now.generation);
    assert!(write().is_err());
    held.store(false, Relaxed);
    silent(&events, ms(300));
    assert!(app.act(Act::Contents).contents.is_empty());
    // Everything works again.
    assert!(matches!(write(), Ok(WriteOutcome::Written(_))));
}

/// Clips can go on coming while the desktop hangs, and each may be an image.
#[test]
fn a_write_that_took_too_long_is_not_kept() {
    if has_run_elsewhere() {
        return;
    }
    let (
        LinuxRig {
            clipboard,
            app: _app,
        },
        held,
    ) = on_a_slow_line();
    let (_events, now) = hear(&clipboard);
    held.store(true, Relaxed);
    let image = Arc::new(noise(1000, 1));
    let clip = ClipData::png(bytes::Bytes::from_owner(Image(image.clone())));
    assert!(clipboard.write(&clip, ID, now.generation).is_err());
    drop(clip);
    std::thread::scope(|scope| {
        let next = || clipboard.write(&ClipData::text("next"), ID, now.generation);
        let next = scope.spawn(next);
        std::thread::sleep(ms(100));
        assert_eq!(Arc::strong_count(&image), 1);
        held.store(false, Relaxed);
        let next = next.join().unwrap();
        assert!(matches!(next, Ok(WriteOutcome::Written(_))), "{next:?}");
    });
}

struct Image(Arc<Vec<u8>>);

impl AsRef<[u8]> for Image {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

#[test]
fn a_pause_stops_a_write_that_waits_for_the_desktop() {
    if has_run_elsewhere() {
        return;
    }
    let (LinuxRig { clipboard, mut app }, held) = on_a_slow_line();
    let (events, now) = hear(&clipboard);
    held.store(true, Relaxed);
    std::thread::scope(|scope| {
        let write = || clipboard.write(&ClipData::text("ours"), ID, now.generation);
        let write = scope.spawn(write);
        std::thread::sleep(ms(100));
        clipboard.set_activity(Activity::Paused);
        std::thread::sleep(ms(100));
        held.store(false, Relaxed);
        assert_eq!(write.join().unwrap(), Ok(WriteOutcome::Superseded));
    });
    assert!(app.act(Act::Contents).contents.is_empty());
    silent(&events, ms(100));
}

/// The news of a copy may come only after the pause in which it was made.
#[test]
fn a_copy_made_during_a_pause_is_old_even_if_the_desktop_is_slow() {
    if has_run_elsewhere() {
        return;
    }
    let (LinuxRig { clipboard, mut app }, held) = on_a_slow_line();
    let (events, _) = hear(&clipboard);
    clipboard.set_activity(Activity::Paused);
    held.store(true, Relaxed);
    app.copy_text("not for others");
    for activity in [Activity::Active, Activity::Paused, Activity::Active] {
        clipboard.set_activity(activity);
    }
    std::thread::sleep(ms(100));
    held.store(false, Relaxed);
    match events.recv_timeout(ms(5000)) {
        Ok(Event::Current(s)) => assert_eq!(s.formats, [Format::Text]),
        other => panic!("{other:?}"),
    }
    silent(&events, ms(300));
    app.copy_text("for everyone");
    changed(&events);
}

#[test]
fn a_display_that_is_not_private_is_refused() {
    if has_run_elsewhere() {
        return;
    }
    for no in ["", "wayland-1", "/nowhere/wayland-1"] {
        let refused = LinuxClipboard::start(options(no)).err().unwrap();
        assert_eq!(refused.kind(), std::io::ErrorKind::InvalidInput, "{no}");
    }
}
