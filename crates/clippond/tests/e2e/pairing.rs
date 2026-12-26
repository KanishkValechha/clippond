//! Pairing, the window it takes, and removing a device again.

use crate::{lab::*, report::Report};
use clippond_clipboard::fake::FakeClipboard;
use clippond_core::{
    api::Command as Order,
    clock::SystemClock,
    control::{self, App, PairingWindow, ProfileLock},
    engine::{Config, Engine, Mdns, Timings},
    net::TcpNet,
};
use std::{sync::Arc, time::Instant};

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
