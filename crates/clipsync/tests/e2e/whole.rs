//! Whole stories: pairing, daily use, removal and quitting.

use crate::{Report, lab::*, limits};
use clipsync_clipboard::fake::FakeClipboard;
use clipsync_core::{
    api::{Command as Order, Delivery, RefusedBecause, View},
    clock::SystemClock,
    control::{self, App, Fake, PairingWindow, ProfileLock, Reply, Request},
    engine::{Config, Engine, Mdns, Timings},
    net::TcpNet,
};
use std::{
    collections::HashSet, net::TcpListener, os::unix::fs::PermissionsExt, sync::Arc, time::Instant,
};

pub fn pairing(r: &mut Report) {
    let all = ["alpha", "beta", "gamma"].map(Daemon::start);
    let [a, b, c] = &all;
    // Checks that each side says who the other is.
    pair(a, b);
    r.passed("paired by link");

    let not_ready = cli(
        &c.dir,
        &["join", &format!("127.0.0.1:{}", a.port)],
        "123456\n",
    );
    assert_eq!(not_ready.code, Some(1));
    assert!(
        not_ready.err.contains("isn't ready to pair"),
        "{not_ready:?}"
    );

    let p = Pairing::open(&a.dir);
    let wrong = if p.code == "000000" {
        "000001"
    } else {
        "000000"
    };
    let said = cli(&c.dir, &["join", &p.address], wrong);
    assert_eq!((said.code, said.err.as_str()), (Some(1), "Wrong code.\n"));
    let said = cli(&c.dir, &["join", &p.address], &p.code);
    assert_eq!(
        (said.code, said.out.as_str()),
        (Some(0), "Paired with alpha.\n")
    );
    assert_eq!(p.done(), "Paired with gamma.");
    r.passed("paired by code, after a wrong one was refused");

    meet(&[a, b, c]);
    let clip = b.copy_text("hello, whoever you are");
    a.receives(&clip, secs(2));
    c.receives(&clip, secs(2));
    r.passed("the other device was introduced");

    // Two people can't get in each other's way.
    let (p, other) = (Pairing::open(&b.dir), Pairing::open(&b.dir));
    assert!(
        (&p.link, &p.code) == (&other.link, &other.code),
        "the second replaced the first's"
    );
    drop(other);
    std::thread::sleep(ms(300));
    let still = b.look(|s| s.view.as_ref().unwrap().pairing.clone());
    assert!(
        still.is_some_and(|o| o.link == p.link),
        "the second one closed or replaced the first's window"
    );
    r.passed("two pairing commands share one window");

    let d = Daemon::start("delta");
    let too_many = "Too many wrong codes, so that code no longer works. The link still does.";
    for (i, want) in ["Wrong code.", "Wrong code.", too_many]
        .into_iter()
        .enumerate()
    {
        let said = cli(
            &d.dir,
            &["join", &p.address],
            &wrong_code(&p.code, i as u32),
        );
        assert_eq!(said.code, Some(1), "{said:?}");
        assert!(said.err.starts_with(want), "wrong code {}: {said:?}", i + 1);
    }
    p.running.line(
        "three times, so it no longer works. The link above still does",
        secs(2),
    );
    let said = cli(&d.dir, &["join", &p.address], &p.code);
    assert_eq!(said.code, Some(1), "the right code still works: {said:?}");
    assert!(d.look(|s| s.view.as_ref().unwrap().devices.is_empty()));
    let said = cli(&d.dir, &["join"], &p.link);
    assert_eq!(
        (said.code, said.out.as_str()),
        (Some(0), "Paired with beta.\n")
    );
    assert_eq!(p.done(), "Paired with delta.");
    r.passed("exactly three wrong codes cancel the code, and not the link");
    let closed = |s: &Story| s.view.as_ref()?.pairing.is_none().then_some(());
    b.until("the window closes with its command", secs(2), closed);

    drop(Pairing::open(&b.dir));
    b.until(
        "the window closes with a command that was killed",
        secs(2),
        closed,
    );
}

fn wrong_code(right: &str, i: u32) -> String {
    let n: u32 = right.parse().unwrap();
    format!("{:06}", (n + 1 + i) % 1_000_000)
}

pub fn commands(r: &mut Report) {
    let nobody = folder("nobody");
    let said = cli(&nobody, &["status"], "");
    assert_eq!(said.code, Some(3), "{said:?}");
    assert!(!nobody.exists(), "asking for the status made a profile");
    assert_eq!(cli(&nobody, &["dance"], "").code, Some(2));

    let (a, b) = (Daemon::start("alpha"), Daemon::start("beta"));
    pair(&a, &b);
    let mode = |name| {
        std::fs::metadata(a.dir.join(name))
            .unwrap()
            .permissions()
            .mode()
            & 0o777
    };
    assert_eq!(
        (mode(""), mode("control.sock"), mode("device.key")),
        (0o700, 0o600, 0o600)
    );

    let mut again = Setup::new("alpha");
    again.dir = a.dir.clone();
    let second = Running::start(&mut again.command());
    // An app brings up the first one's window instead, and is content.
    if is_own_daemon() {
        second.line("Clip Sync is already running", secs(5));
        assert_eq!(second.end().1, Some(1));
    } else {
        second.end();
    }
    assert_eq!(
        a.ask(Request::View),
        Reply::View(Box::new(a.look(|s| s.view.clone().unwrap())))
    );
    r.passed("a second launch is refused and does no harm");

    let secret = "nobody may see this";
    let c = a.copy_text(secret);
    b.receives(&c, secs(2));
    let status = cli(&a.dir, &["status"], "");
    assert!(status.out.contains("beta: on its clipboard"), "{status:?}");
    assert!(
        cli(&a.dir, &["devices"], "")
            .out
            .starts_with("beta  Connected")
    );
    let json = cli(&a.dir, &["status", "--json"], "").out;
    let view: View = serde_json::from_str(&json).unwrap();
    assert_eq!(view.last.unwrap().id, c.id);
    assert!(!json.contains(secret) && !status.out.contains(secret));
    r.passed("status in words and as JSON, without the clip");

    assert_eq!(cli(&b.dir, &["pause"], "").out, "Paused.\n");
    let writes = a.look(Story::writes);
    let private = b.copy_unwatched(Fake::CopyText("copied while paused".into()));
    let missed = a.copy_text("while the other is paused");
    let refused = Delivery::Refused {
        reason: RefusedBecause::Paused,
    };
    a.until("it is refused", secs(2), |s| {
        s.first_delivery(missed.id, b.id, |d| *d == refused)
    });
    // Time for the other direction to go wrong.
    std::thread::sleep(ms(500));
    let went = (a.look(Story::writes) - writes, b.times_written(&missed));
    assert_eq!(
        went,
        (0, 0),
        "clips that left and reached the paused device"
    );
    assert_eq!(
        (a.contents().digest, b.contents().digest),
        (missed.digest.clone(), private.clone())
    );
    assert_eq!(a.status_of("  beta: "), "it is paused");
    assert_eq!(cli(&b.dir, &["resume"], "").out, "Syncing again.\n");
    // Nobody saw when that copy was made, so it counts as made now and stays.
    std::thread::sleep(ms(500));
    assert_eq!(
        (b.times_written(&missed), b.contents().digest),
        (0, private)
    );

    assert_eq!(cli(&b.dir, &["pause"], "").code, Some(0));
    let missed = a.copy_text("while the other is paused again");
    assert_eq!(cli(&b.dir, &["resume"], "").code, Some(0));
    b.receives(&missed, secs(2));

    assert_eq!(cli(&b.dir, &["pause"], "").code, Some(0));
    b.copy_unwatched(Fake::CopyText("copied while paused, and the newest".into()));
    assert_eq!(cli(&b.dir, &["resume"], "").code, Some(0));
    let after = b.copy_text("copied after that");
    a.receives(&after, secs(2));
    assert_eq!(a.look(Story::writes) - writes, 1);
    r.passed("nothing goes either way while paused, and what was copied then stays private");

    let nothing = cli(&a.dir, &["fetch", "beta"], "");
    assert_eq!(nothing.code, Some(1));
    assert!(
        nothing.err.starts_with("beta has nothing older"),
        "{nothing:?}"
    );

    if is_own_daemon() {
        let taken = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut late = Setup::new("late");
        late.port = taken.local_addr().unwrap().port();
        let late = Running::start(&mut late.command());
        late.line(
            &format!(
                "Another program is using port {}",
                taken.local_addr().unwrap().port()
            ),
            secs(5),
        );
        r.passed("a port that is taken is reported");
    }

    assert_eq!(cli(&a.dir, &["remove", "nobody"], "").code, Some(1));
    assert_eq!(cli(&a.dir, &["remove", "Beta"], "").code, Some(0));
    b.until("it learns that it was removed", secs(5), |s| {
        s.view.as_ref()?.devices.is_empty().then_some(())
    });
    r.passed("remove");
}

/// Whoever reads too slowly is cut off, and must not take that for the end.
pub fn watch_after_being_cut_off(r: &mut Report) {
    let (a, b) = (Daemon::start("alpha"), Daemon::start("beta"));
    pair(&a, &b);
    let watch = Running::cli(&a.dir, "watch");
    watch.line("beta: Connected", secs(5));
    watch.process.signal(libc::SIGSTOP);
    for i in 0..300 {
        a.copy_text(format!("news {i}"));
    }
    // It is given five seconds.
    std::thread::sleep(secs(6));
    watch.process.signal(libc::SIGCONT);
    watch.line(
        "This fell behind and missed some news. Going on from here.",
        secs(5),
    );
    b.receives(
        &a.copy_text("something that is 36 characters long"),
        secs(2),
    );
    watch.line("New clip: text, 36 bytes, copied here", secs(5));
    assert_eq!(cli(&a.dir, &["stop"], "").code, Some(0));
    assert_eq!(watch.end(), ("Clip Sync has quit.".into(), Some(0)));
    r.passed("watch goes on after falling behind, and says so");
}

/// This test in the role of the desktop app: an engine, a pairing screen of its
/// own, and the socket.
pub fn embedded_in_an_app(r: &mut Report) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let dir = folder("app");
    let lock = ProfileLock::take(&dir).unwrap().unwrap();
    let config = Config {
        dir: dir.clone(),
        name: Some("app".into()),
        platform: "test".into(),
        listen: ([127, 0, 0, 1], free_port()).into(),
        advertise: None,
        extra_peers: Vec::new(),
        mdns: Mdns::Off,
        timings: Timings::default(),
        clipboard: Arc::new(FakeClipboard::new()),
        net: Arc::new(TcpNet::default()),
        clock: Arc::new(SystemClock { skew_ms: 0 }),
        inline_clipboard: None,
    };
    let engine = runtime.block_on(Engine::start(config)).unwrap();
    let pairing = PairingWindow::new(engine.clone());
    let app = App {
        engine: engine.clone(),
        pairing: pairing.clone(),
        show: None,
        fake: None,
    };
    let server = {
        let _inside = runtime.enter();
        control::serve(&lock, app).unwrap()
    };
    let offer = || engine.view().borrow().pairing.clone();

    let screen = pairing.hold();
    let command = Pairing::open(&dir);
    assert!(offer().is_some_and(|o| o.link == command.link));
    drop(command);
    std::thread::sleep(ms(300));
    assert!(offer().is_some(), "the command closed the app's own window");
    r.passed("a pairing command leaves the app's own window open");

    let command = Pairing::open(&dir);
    drop(screen);
    std::thread::sleep(ms(300));
    assert!(
        offer().is_some_and(|o| o.link == command.link),
        "the app closed the command's window"
    );
    // An app should not do this, and then the command must not wait for ever.
    engine.send(Order::StopPairing);
    let end = command.running.end();
    assert_eq!(
        end,
        (
            "Pairing was closed before another device joined.".into(),
            Some(1)
        )
    );
    r.passed("a pairing command ends when the link and code are gone");

    drop(server);
    assert_eq!(
        cli(&dir, &["status"], "").code,
        Some(1),
        "it is running and doesn't answer"
    );
    engine.send(Order::Shutdown);
    runtime.block_on(engine.stopped());
}

/// Takes over five minutes, so only a long run has it.
pub fn a_clip_too_old_to_come_by_itself(r: &mut Report) {
    if loop_length() < secs(360) {
        return;
    }
    let (a, b) = (Daemon::start("alpha"), Daemon::start("beta"));
    pair(&a, &b);
    let b = b.kill();
    let c = a.copy_text("an old one");
    std::thread::sleep(secs(302));
    let b = b.start();
    meet(&[&a, &b]);
    b.until("it is told about the old clip", secs(2), |s| {
        s.device("alpha")?.has_older_clip.then_some(())
    });
    std::thread::sleep(ms(500));
    assert_eq!(b.times_written(&c), 0);
    let said = cli(&b.dir, &["status"], "");
    assert!(said.out.contains("clipsync fetch"), "{said:?}");
    let said = cli(&b.dir, &["fetch", "alpha"], "");
    let want = "Got it from alpha. It is on this device's clipboard.\n";
    assert_eq!(
        (said.code, said.out.as_str()),
        (Some(0), want),
        "{}",
        said.err
    );
    b.receives(&c, secs(1));
    r.passed("a clip over five minutes old comes when asked for, and only then");
}

fn loop_length() -> std::time::Duration {
    let given = std::env::var("CLIPSYNC_LOOP_SECS").ok();
    secs(given.map_or(20, |s| s.parse().expect("a number of seconds")))
}

/// Copies at random on three devices. Most copies are given time to arrive,
/// and must then arrive exactly once everywhere. Now and then several happen
/// at the same moment. Then all three must agree on one, which arrives once.
pub fn three_devices(r: &mut Report) {
    let length = loop_length();
    let all = ["alpha", "beta", "gamma"].map(Daemon::start);
    let [a, b, c] = &all;
    pair(a, b);
    pair(a, c);
    meet(&[a, b, c]);
    let mut dice = Dice::new("three-devices");
    let start = Instant::now();
    let mut settled = Vec::new();
    let (mut clips, mut bursts) = (0u64, 0);
    let mut slowest: f64 = 0.0;
    while start.elapsed() < length {
        let burst = if dice.below(6) == 0 {
            2 + dice.below(3)
        } else {
            1
        };
        let mut copied = Vec::new();
        for _ in 0..burst {
            clips += 1;
            let who = dice.below(3) as usize;
            let what = match dice.below(20) {
                0 => {
                    let bytes = (300 << 10) + dice.below(700 << 10) as usize;
                    Fake::CopyNoise {
                        png: true,
                        bytes,
                        seed: clips,
                    }
                }
                1 | 2 => {
                    let bytes = 1000 + dice.below(200 << 10) as usize;
                    Fake::CopyNoise {
                        png: false,
                        bytes,
                        seed: clips,
                    }
                }
                _ => Fake::CopyText(format!("clip {clips}")),
            };
            copied.push((who, all[who].copy(what)));
            if burst > 1 {
                std::thread::sleep(ms(dice.below(30)));
            }
        }
        let (who, winner) = if burst == 1 {
            copied.remove(0)
        } else {
            bursts += 1;
            agree(&all, copied)
        };
        for (_, d) in all.iter().enumerate().filter(|(i, _)| *i != who) {
            let at = d.receives(&winner, secs(5));
            if burst == 1 {
                slowest = slowest.max(between(winner.at, at));
            }
        }
        settled.push((who, winner));
        std::thread::sleep(ms(dice.below(150)));
    }

    // And then silence.
    std::thread::sleep(ms(500));
    let events = |d: &Daemon| d.look(|s| s.stages.values().map(Vec::len).sum::<usize>());
    let before = all.each_ref().map(events);
    std::thread::sleep(secs(3));
    assert_eq!(
        all.each_ref().map(events),
        before,
        "something is still going round"
    );

    for (i, d) in all.iter().enumerate() {
        assert_eq!(d.look(|s| s.missed), 0);
        for (_, clip) in settled.iter().filter(|(who, _)| *who != i) {
            assert_eq!(d.times_written(clip), 1, "{}: {:?}", d.name, clip.id);
        }
        // What the clipboard itself saw. It keeps the last 10,000.
        let Reply::Writes(ids) = d.ask(Request::Fake(Fake::Writes)) else {
            panic!()
        };
        assert_eq!(
            ids.iter().collect::<HashSet<_>>().len(),
            ids.len(),
            "{}: twice",
            d.name
        );
        assert_eq!(ids.len(), d.look(Story::writes).min(10_000));
        assert_eq!(d.contents(), a.contents());
    }
    r.info("random copies on three devices", clips as f64, "clips");
    r.info("of which moments with several copies", bursts as f64, "");
    r.info("for", length.as_secs_f64(), "s");
    r.info("slowest delivery", slowest, "ms");
    r.passed("each clip arrived once on each device, then silence");
}

/// Waits until everyone has the same clip, and says which it was.
fn agree(all: &[Daemon; 3], mut copied: Vec<(usize, Copied)>) -> (usize, Copied) {
    let start = Instant::now();
    loop {
        let has = all.each_ref().map(|d| d.contents().digest);
        let winner = copied
            .iter()
            .position(|(_, c)| has.iter().all(|h| *h == c.digest));
        if let Some(i) = winner {
            return copied.swap_remove(i);
        }
        assert!(start.elapsed() < secs(5), "they do not agree");
        std::thread::sleep(ms(2));
    }
}

pub fn removal_while_offline(r: &mut Report) {
    let [a, b, c] = ["alpha", "beta", "gamma"].map(Daemon::start);
    pair(&a, &b);
    pair(&a, &c);
    meet(&[&a, &b, &c]);
    // They were introduced a moment ago, which a crash right now could undo.
    for (d, other) in [(&b, "gamma"), (&c, "beta")] {
        let start = Instant::now();
        while !std::fs::read_to_string(d.dir.join("devices.json"))
            .unwrap()
            .contains(other)
        {
            assert!(start.elapsed() < secs(5), "{} was never saved", other);
            std::thread::sleep(ms(5));
        }
    }
    // Killed, so that neither can hear about it.
    let (b, c) = (b.kill(), c.kill());
    let said = cli(&a.dir, &["remove", "gamma"], "");
    assert_eq!(said.code, Some(0), "{said:?}");
    let b = b.start();
    meet(&[&a, &b]);
    b.until("it hears about the removal", secs(5), |s| {
        s.device("gamma").is_none().then_some(())
    });
    let c = c.start();
    c.until("both refuse it", secs(15), |s| {
        let refused = |name| {
            let why = s.device(name)?.reason.as_ref()?;
            why.contains("no longer trusts this device").then_some(())
        };
        refused("alpha").and(refused("beta"))
    });
    let clip = b.copy_text("not for gamma");
    a.receives(&clip, secs(2));
    let theirs = c.copy_text("from gamma");
    std::thread::sleep(secs(1));
    assert_eq!(
        (
            c.times_written(&clip),
            a.times_written(&theirs),
            b.times_written(&theirs)
        ),
        (0, 0, 0)
    );
    r.passed("a device removed while others were offline is refused by all");
}

pub fn shutdown(r: &mut Report) {
    let a = Daemon::start("alpha");
    let mut b = Daemon::start("beta");
    pair(&a, &b);
    let mut times = Vec::new();
    for how in ["SIGTERM", "SIGINT", "SIGHUP", "stop"] {
        let start = Instant::now();
        match how {
            "SIGTERM" => b.process.signal(libc::SIGTERM),
            "SIGINT" => b.process.signal(libc::SIGINT),
            "SIGHUP" => b.process.signal(libc::SIGHUP),
            _ => assert_eq!(cli(&b.dir, &["stop"], "").out, "Stopped.\n"),
        }
        let status = b.process.wait(secs(5));
        times.push(start.elapsed().as_secs_f64() * 1e3);
        assert_eq!(status.code(), Some(0), "{how}");
        assert!(!b.dir.join("control.sock").exists());
        a.until("it says goodbye", secs(1), |s| {
            let why = s.device("beta")?.reason.as_deref()?;
            (why == "Clip Sync was closed on beta.").then_some(())
        });
        // The same port and folder are free again.
        b = b.kill().start();
        meet(&[&a, &b]);
    }
    r.worst(
        "SIGTERM, SIGINT, SIGHUP and stop: gone",
        &times,
        limits(1000.0, 1000.0),
    );
    r.passed("each said goodbye and could start again at once");

    // The other side can't take part in the goodbye.
    a.process.signal(libc::SIGSTOP);
    let start = Instant::now();
    b.process.signal(libc::SIGTERM);
    assert_eq!(b.process.wait(secs(5)).code(), Some(0));
    let took = start.elapsed().as_secs_f64() * 1e3;
    r.judge(
        "SIGTERM while the other device is frozen: gone",
        took,
        "ms",
        limits(1000.0, 1000.0),
    );
}

pub fn a_panic_leaves_nothing_running(r: &mut Report) {
    let mut pid = 0;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let d = Daemon::start("alpha");
        pid = d.process.pid();
        d.process.signal(libc::SIGSTOP);
        std::panic::resume_unwind(Box::new("on purpose"));
    }));
    assert!(result.is_err());
    assert!(pid != 0 && !leftovers().contains(&pid));
    r.passed("a panic takes its daemons along, even frozen ones");
}
