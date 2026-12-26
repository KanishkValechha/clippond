//! What is left when it ends, and what it does while nothing happens.

use super::*;

/// Open files of this process, by what they are.
fn open_files() -> usize {
    std::fs::read_dir("/proc/self/fd").unwrap().count()
}

/// Our own thread, by its name, if it runs.
fn threads() -> Vec<std::path::PathBuf> {
    let all = std::fs::read_dir("/proc/self/task").unwrap();
    let ours = |p: &std::path::PathBuf| {
        std::fs::read(p.join("comm")).is_ok_and(|name| name == b"clipboard\n")
    };
    all.map(|e| e.unwrap().path()).filter(ours).collect()
}

/// Set in a process that runs one test alone. The value is the test's own.
const ALONE: &str = "CLIPPOND_TEST_ALONE";

/// One of these tests in a process of its own.
fn again(name: &str, value: &str) -> Command {
    let mut again = Command::new(std::env::current_exe().unwrap());
    again.args([
        "--exact",
        &format!("linux::stopping::{name}"),
        "--nocapture",
    ]);
    again.env(ALONE, value);
    again
}

/// Others in this process open files and start threads too. So this runs the
/// test elsewhere, unless this is already there.
fn alone(name: &str) -> bool {
    if std::env::var_os(ALONE).is_some() {
        return true;
    }
    assert!(again(name, "yes").status().unwrap().success());
    false
}

#[test]
fn nothing_is_left() {
    if has_run_elsewhere() || !alone("nothing_is_left") {
        return;
    }
    let name = unique_name();
    let mut app = OtherApp::start(Path::new(OTHER_APP), &name);
    let before = open_files();
    for _ in 0..3 {
        let clipboard = LinuxClipboard::start(options(&name)).unwrap();
        let (_events, now) = hear(&clipboard);
        let clip = ClipData::png(noise(5 << 20, 1));
        clipboard.write(&clip, ID, now.generation).unwrap();
        assert_eq!(threads().len(), 1);
        app.begin(&Act::Contents);
        let start = Instant::now();
        drop(clipboard);
        assert!(start.elapsed() < ms(100), "{:?}", start.elapsed());
        // The kernel may list a thread for a moment after it has ended.
        while !threads().is_empty() {
            assert!(start.elapsed() < ms(200), "it goes on");
        }
        assert_eq!(open_files(), before);
        app.finish();
    }
    // It went with us.
    assert!(app.act(Act::Contents).contents.is_empty());
}

#[test]
fn the_sink_may_hold_the_last_reference() {
    if has_run_elsewhere() {
        return;
    }
    let mut rig = LinuxRig::new();
    let clipboard =
        std::sync::Arc::new(LinuxClipboard::start(options(&rig.app.pasteboard)).unwrap());
    let (tell, ended) = mpsc::channel();
    let held = std::sync::Mutex::new(Some(clipboard.clone()));
    clipboard.subscribe(Box::new(move |e| {
        if matches!(e, Event::Changed(_)) {
            drop(held.lock().unwrap().take());
            tell.send(()).unwrap();
        }
    }));
    drop(clipboard);
    rig.app.copy_text("x");
    assert_eq!(ended.recv_timeout(ms(1000)), Ok(()));
    // The thread and its sink are gone.
    assert_eq!(
        ended.recv_timeout(ms(1000)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
}

/// It may be asked for a paste and to stop at the same moment. Whoever pastes
/// would wait for as long as this process keeps the pipe.
#[test]
fn no_paste_is_left_open() {
    if has_run_elsewhere() || !alone("no_paste_is_left_open") {
        return;
    }
    let name = unique_name();
    let mut app = OtherApp::start(Path::new(OTHER_APP), &name);
    let before = open_files();
    let clipboard = LinuxClipboard::start(options(&name)).unwrap();
    clipboard.copy("ours", false).unwrap();
    // Busy until it has been asked for both.
    let (begin, begun) = mpsc::channel();
    let (end, ended) = mpsc::channel::<()>();
    let ended = std::sync::Mutex::new(ended);
    clipboard.subscribe(Box::new(move |_| {
        begin.send(()).unwrap();
        ended.lock().unwrap().recv().unwrap();
    }));
    begun.recv().unwrap();
    app.begin(&Act::Contents);
    std::thread::sleep(ms(200));
    let stopping = std::thread::spawn(move || drop(clipboard));
    std::thread::sleep(ms(50));
    end.send(()).unwrap();
    stopping.join().unwrap();
    drop(end);
    assert_eq!(open_files(), before);
    app.finish();
}

#[test]
fn nothing_wakes_it_while_nothing_happens() {
    if has_run_elsewhere() || !alone("nothing_wakes_it_while_nothing_happens") {
        return;
    }
    let (mut rig, events, _) = LinuxRig::heard();
    rig.app.copy_text("x");
    let theirs = changed(&events);
    rig.write(&ClipData::text("ours"), &theirs);
    let [thread] = &threads()[..] else {
        panic!("one thread")
    };
    let switches = || {
        let status = std::fs::read_to_string(thread.join("status")).unwrap();
        let line = status.lines().find(|l| l.starts_with("voluntary"));
        line.unwrap().to_string()
    };
    for activity in [Activity::Active, Activity::Background, Activity::Paused] {
        rig.clipboard.set_activity(activity);
        std::thread::sleep(ms(100));
        let before = switches();
        std::thread::sleep(ms(2000));
        assert_eq!(switches(), before, "{activity:?}");
    }
}

/// Without a surface nothing can take the focus, and without a keyboard nothing
/// can be overheard.
#[test]
fn it_asks_the_desktop_for_the_clipboard_alone() {
    if has_run_elsewhere() {
        return;
    }
    if let Ok(display) = std::env::var(ALONE) {
        let clipboard = LinuxClipboard::start(options(&display)).unwrap();
        let (_events, theirs) = hear(&clipboard);
        let read = clipboard.read(theirs.generation, &[Format::Text], Limits::default());
        assert_eq!(read, Ok(ClipData::text("theirs")));
        clipboard
            .write(&ClipData::text("ours"), ID, theirs.generation)
            .unwrap();
        return;
    }
    let mut app = OtherApp::start(Path::new(OTHER_APP), &unique_name());
    app.copy_text("theirs");
    let mut again = again(
        "it_asks_the_desktop_for_the_clipboard_alone",
        &app.pasteboard,
    );
    // Has the Wayland library print everything that is said.
    let said = again.env("WAYLAND_DEBUG", "client").output().unwrap();
    assert!(said.status.success());
    let said = String::from_utf8_lossy(&said.stderr);
    let requests = said.lines().filter_map(|l| l.split_once(" -> "));
    let to = requests.filter_map(|(_, r)| Some(r.split_once(['@', '#'])?.0));
    let to: std::collections::BTreeSet<_> = to.collect();
    let known = [
        "ext_data_control_device_v1",
        "ext_data_control_manager_v1",
        "ext_data_control_offer_v1",
        "ext_data_control_source_v1",
        "wl_display",
        "wl_registry",
    ];
    assert!(to.iter().eq(&known), "{to:?}");
}
