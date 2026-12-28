//! What the command line does, and how a daemon ends.

use crate::{
    lab::*,
    report::{Report, limits},
};
use clippond_core::{
    api::{Delivery, RefusedBecause, View},
    control::{Fake, Reply, Request},
};
use std::{net::TcpListener, os::unix::fs::PermissionsExt, time::Instant};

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
        second.line("Clippond is already running", secs(5));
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
    if is_own_daemon() && cfg!(target_os = "linux") {
        let mut deaf = Setup::new("deaf");
        // No desktop listens there.
        let socket = a.dir.join("device.key").display().to_string();
        deaf.clipboard = vec!["--pasteboard".into(), socket];
        let deaf = Running::start(&mut deaf.command());
        deaf.line("This needs a Wayland desktop.", secs(5));
        assert_eq!(deaf.end().1, Some(1));
        r.passed("a missing clipboard is reported");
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
    watch.process.freeze();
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
    assert_eq!(watch.end(), ("Clippond has quit.".into(), Some(0)));
    r.passed("watch goes on after falling behind, and says so");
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
            (why == "Clippond was closed on beta.").then_some(())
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
    a.process.freeze();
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
        d.process.freeze();
        std::panic::resume_unwind(Box::new("on purpose"));
    }));
    assert!(result.is_err());
    assert!(pid != 0 && !leftovers().contains(&pid));
    r.passed("a panic takes its daemons along, even frozen ones");
}
