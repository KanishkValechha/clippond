//! Stopping in time, and leaving no process behind.

use super::*;

/// Runs as a program of its own, to be killed.
#[test]
#[ignore = "a part of no_orphans"]
fn parent() {
    let name = std::env::var("CLIPPOND_TEST_BOARD").unwrap();
    let c = MacClipboard::start(options(&name, 20)).unwrap();
    c.subscribe(Box::new(|_| {}));
    println!("helper {}", c.helper_pid().unwrap());
    if std::env::var_os("CLIPPOND_TEST_HOLDER").is_some() {
        // By accident, another program gets everything that is open here.
        for fd in 3..100 {
            // SAFETY: no preconditions. Most of them are not even open.
            unsafe { libc::fcntl(fd, libc::F_SETFD, 0) };
        }
        let quiet = std::process::Stdio::null;
        let mut sleep = Command::new("/bin/sleep");
        let mut holder = sleep
            .arg("20")
            .stdout(quiet())
            .stderr(quiet())
            .spawn()
            .unwrap();
        println!("holder {}", holder.id());
        std::thread::spawn(move || holder.wait());
    }
    // Hangs in here in one of the two cases.
    let _ = c.read(Generation(u64::MAX), &[Format::Text], Limits::default());
    for g in 1..20 {
        let limits = Limits {
            timeout: Duration::from_secs(100),
            ..Limits::default()
        };
        let _ = c.read(Generation(g), &[Format::Text], limits);
    }
    println!("ready");
    std::thread::sleep(Duration::from_secs(60));
}

#[test]
fn no_orphans() {
    // The last one is about a pipe that stays open when the parent is dead.
    for (stuck, held) in [(false, false), (true, false), (false, true)] {
        let mut app = OtherApp::start(Path::new(OTHER_APP), &unique_name());
        if stuck {
            app.act(Act::Promise {
                names: vec![TEXT.into()],
                after_ms: None,
                mark: None,
            });
        }
        let mut parent = Command::new(std::env::current_exe().unwrap());
        parent
            .args([
                "--ignored",
                "--exact",
                "macos::stopping::parent",
                "--nocapture",
            ])
            .env("CLIPPOND_TEST_BOARD", &app.pasteboard)
            .stdout(std::process::Stdio::piped());
        if held {
            parent.env("CLIPPOND_TEST_HOLDER", "1");
        }
        let mut parent = parent.spawn().unwrap();
        let out = std::io::BufReader::new(parent.stdout.take().unwrap());
        let mut lines = std::io::BufRead::lines(out).map_while(Result::ok);
        let mut pid_of = |who: &str| -> i32 {
            let line = lines.find(|l| l.contains(who)).unwrap();
            line.rsplit(' ').next().unwrap().parse().unwrap()
        };
        let helper = pid_of("helper ");
        let holder = held.then(|| pid_of("holder "));
        if stuck {
            std::thread::sleep(ms(500));
        } else {
            assert!(lines.any(|l| l.contains("ready")));
        }
        assert!(is_running(helper));
        parent.kill().unwrap();
        let took = gone_within(helper, ms(1000));
        println!("stuck: {stuck}, the helper left {took:?} after its parent was killed");
        parent.wait().unwrap();
        if let Some(h) = holder {
            assert!(is_running(h), "it held nothing");
            signal(h, libc::SIGKILL);
        }
        if stuck {
            app.die();
        }
    }
}

fn children() -> usize {
    let me = std::process::id().to_string();
    let out = Command::new("pgrep")
        .args(["-P", &me])
        .output()
        .unwrap()
        .stdout;
    // Leaving out `pgrep` itself, which leaves itself out.
    String::from_utf8_lossy(&out).lines().count()
}

/// Run by itself, because it counts this program's processes.
#[test]
#[ignore = "counts processes, so it has to run alone"]
fn two_hundred_starts_and_stops() {
    let before = children();
    let fds = || std::fs::read_dir("/dev/fd").unwrap().count();
    let open = fds();
    let start = Instant::now();
    for i in 0..200 {
        let name = unique_name();
        let c = MacClipboard::start(options(&name, 20)).unwrap();
        // At every stage of coming up.
        if i % 4 > 0 {
            c.subscribe(Box::new(|_| {}));
        }
        if i % 4 > 1 {
            c.write(&ClipData::text("x"), ClipId([1; 16]), Generation(0))
                .unwrap();
        }
        if i % 4 > 2 {
            std::thread::sleep(ms(10));
        }
        drop(c);
        let released = Command::new(OTHER_APP)
            .args(["--release", &name])
            .status()
            .unwrap();
        assert!(released.success());
    }
    println!("200 starts and stops in {:?}", start.elapsed());
    assert_eq!(children(), before, "processes were left over");
    assert_eq!(fds(), open, "pipes were left open");
}

#[test]
fn stopping_is_quick_and_may_happen_in_the_sink() {
    let (rig, _events) = MacRig::heard(20);
    let helper = rig.helper();
    let start = Instant::now();
    drop(rig);
    assert!(start.elapsed() < ms(1000), "{:?}", start.elapsed());
    assert!(!is_running(helper));

    let name = unique_name();
    let mut app = OtherApp::start(Path::new(OTHER_APP), &name);
    let c = Arc::new(Mutex::new(None));
    let held = c.clone();
    let clipboard = MacClipboard::start(options(&name, 20)).unwrap();
    let helper = clipboard.helper_pid().unwrap() as i32;
    let (tell, done) = mpsc::channel();
    clipboard.subscribe(Box::new(move |e| {
        if let Event::Changed(_) = e {
            drop(held.lock().unwrap().take());
        }
        tell.send(()).unwrap();
    }));
    *c.lock().unwrap() = Some(clipboard);
    done.recv_timeout(ms(5000)).unwrap();
    app.copy_text("x");
    done.recv_timeout(ms(5000)).unwrap();
    gone_within(helper, ms(1000));
}

/// Often the moment falls between the end of one helper and the start of the
/// next.
#[test]
fn stopping_works_while_a_helper_is_being_replaced() {
    for i in 0..80 {
        let name = unique_name();
        let c = MacClipboard::start(options(&name, 20)).unwrap();
        signal(c.helper_pid().unwrap() as i32, libc::SIGKILL);
        // It waits for 100 ms after one that did nothing yet.
        std::thread::sleep(Duration::from_micros(98_000 + i * 250));
        let start = Instant::now();
        drop(c);
        assert!(start.elapsed() < ms(1000), "{i}: {:?}", start.elapsed());
        let out = Command::new("pgrep")
            .args(["-f", &format!("{name} ")])
            .output()
            .unwrap();
        assert!(out.stdout.is_empty(), "{i}: a helper was left over");
        Command::new(OTHER_APP)
            .args(["--release", &name])
            .status()
            .unwrap();
    }
}

#[test]
fn stopping_does_not_wait_for_the_sink() {
    let rig = MacRig::every(20, Access::Allowed);
    let (told, inside) = mpsc::channel();
    rig.clipboard.subscribe(Box::new(move |_| {
        told.send(()).unwrap();
        std::thread::sleep(Duration::from_secs(20));
    }));
    inside.recv_timeout(ms(5000)).unwrap();
    let helper = rig.helper();
    let start = Instant::now();
    drop(rig);
    assert!(start.elapsed() < ms(4000), "{:?}", start.elapsed());
    // The supervisor would have buried it.
    // SAFETY: no preconditions. It is a child of ours.
    unsafe { libc::waitpid(helper, std::ptr::null_mut(), libc::WNOHANG) };
    gone_within(helper, ms(1000));
}
