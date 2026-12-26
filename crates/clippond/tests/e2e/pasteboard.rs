//! Two daemons, two private pasteboards, and other apps that copy and paste.

use crate::{
    lab::*,
    report::{Report, limits},
    speed::percentile,
};
use clippond_clipboard::conformance::{Act, Content, Did, OtherApp};
use clippond_core::api::{Delivery, DeviceState, NotSent, NoticeKind, Stage};
use std::process::Command;

const TEXT: &str = "public.utf8-plain-text";

struct Side {
    // The daemon goes first, or its helper would bring the pasteboard back.
    daemon: Daemon,
    app: OtherApp,
}

fn side(name: &str, every_ms: u64) -> Side {
    let app = new_other_app();
    Side {
        daemon: Setup::new(name).on_pasteboard(&app, every_ms).start(),
        app,
    }
}

fn two(every_ms: u64) -> (Side, Side) {
    let (mut a, mut b) = (side("alpha", every_ms), side("beta", every_ms));
    pair(&a.daemon, &b.daemon);
    a.is_watching();
    b.is_watching();
    (a, b)
}

fn wait_for(text: &str, limit_ms: u64) -> Act {
    Act::AwaitText {
        text: text.into(),
        within_ms: limit_ms,
    }
}

impl Side {
    /// What was copied before the first look counts as old, and stays here. So
    /// copy until one is noticed.
    fn is_watching(&mut self) {
        let start = std::time::Instant::now();
        while self.daemon.look(|s| s.copies.is_empty()) {
            assert!(start.elapsed() < secs(5), "it never looks");
            self.app.copy_text(format!("{} is ready", self.daemon.name));
            std::thread::sleep(ms(200));
        }
    }
    /// How many clips were written and noticed here so far.
    fn counts(&self) -> (usize, usize) {
        self.daemon.look(|s| (s.writes(), s.copies.len()))
    }
    fn pastes(&mut self, text: &str, limit_ms: u64) -> Did {
        self.app.act(wait_for(text, limit_ms))
    }
    /// The size and fingerprint of what is there under a name.
    fn has(&mut self, name: &str) -> Option<(usize, u64)> {
        let all = self.app.act(Act::Contents).contents;
        all.into_iter()
            .find(|(n, ..)| n == name)
            .map(|(_, len, print)| (len, print))
    }
    fn helper(&self) -> i32 {
        let out = Command::new("pgrep")
            .args([
                "-P",
                &self.daemon.process.pid().to_string(),
                "-f",
                "clipboard-helper",
            ])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .expect("one helper")
    }
}

/// From the moment an app has copied until another app on the other device could
/// paste it, in milliseconds, with the parts it consists of.
struct Trip {
    whole: f64,
    parts: [f64; 4],
}
const PARTS: [&str; 4] = [
    "until noticed, 20 ms of it to settle",
    "reading",
    "engine and network",
    "writing and seeing it",
];

fn trip(a: &mut Side, b: &mut Side, text: &str) -> Trip {
    b.app.begin(&wait_for(text, 10_000));
    let before = a.daemon.look(|s| s.copies.len());
    let copied = a.app.copy_text(text).done_ns;
    let there = b.app.finish();
    if !there.well {
        let sent = a.daemon.look(|s| (s.copies.len() - before, s.missed));
        let arrived = b.daemon.look(|s| (s.writes(), s.missed));
        let (from, to) = (a.has(TEXT), b.has(TEXT));
        panic!("it never arrived: {sent:?} {arrived:?}, {from:?} became {to:?}");
    }
    let noticed = |s: &Story| s.copies.get(before).copied();
    let (id, noticed) = a.daemon.until("the copy is noticed", secs(5), noticed);
    let read = a
        .daemon
        .until("it is read", secs(5), |s| s.at(id, Stage::Read));
    let arrived = b
        .daemon
        .until("it arrives", secs(5), |s| s.at(id, Stage::Received));
    Trip {
        whole: between(copied, there.done_ns),
        parts: [
            between(copied, noticed),
            between(noticed, read),
            between(read, arrived),
            between(arrived, there.done_ns),
        ],
    }
}

pub fn text(r: &mut Report) {
    // The first is how often it looks while somebody uses the computer. It is
    // more often while Command is held, or right after a click.
    for (every, n, limit) in [(100, 240, Some(limits(120.0, 180.0))), (25, 100, None)] {
        let (mut a, mut b) = two(every);
        let mut dice = Dice::new("pasteboard-text");
        let (written, noticed) = b.counts();
        let trips: Vec<_> = (0..n)
            .map(|i| {
                // At any moment between two looks.
                std::thread::sleep(std::time::Duration::from_micros(dice.below(every * 1000)));
                trip(&mut a, &mut b, &format!("clip {i:0>90} every {every}"))
            })
            .collect();
        let sorted = |f: &dyn Fn(&Trip) -> f64| {
            let mut all: Vec<_> = trips.iter().map(f).collect();
            all.sort_by(f64::total_cmp);
            all
        };
        let whole = sorted(&|t| t.whole);
        let what = format!("copy to paste, looks fixed at {every} ms, x{n}");
        r.info(format!("{what}, p50"), percentile(&whole, 50), "ms");
        match limit {
            Some(l) => r.speed(format!("{what}, p95"), percentile(&whole, 95), "ms", l),
            None => r.info(format!("{what}, p95"), percentile(&whole, 95), "ms"),
        }
        r.info(format!("{what}, worst"), whole[n - 1], "ms");
        for (i, part) in PARTS.iter().enumerate() {
            let times = sorted(&|t| t.parts[i]);
            r.info(format!("  {part}, p50"), percentile(&times, 50), "ms");
            r.info(format!("  {part}, p95"), percentile(&times, 95), "ms");
        }
        assert_eq!(b.counts(), (written + n, noticed), "echoes or repeats");
    }
}

pub fn images(r: &mut Report) {
    let (mut a, mut b) = two(100);
    for (what, kind, content) in &[
        (
            "PNG of 1700x1200",
            "public.png",
            Content::Png {
                width: 1700,
                height: 1200,
            },
        ),
        (
            "TIFF of 3000x2000",
            "public.tiff",
            Content::Tiff {
                width: 3000,
                height: 2000,
            },
        ),
    ] {
        let mut times = Vec::new();
        for i in 0..10 {
            let before = b.daemon.look(Story::writes);
            // The same one again would not be written again.
            let content = match *content {
                Content::Png { width, height } => Content::Png {
                    width,
                    height: height + i,
                },
                Content::Tiff { width, height } => Content::Tiff {
                    width,
                    height: height + i,
                },
                _ => unreachable!(),
            };
            let copied = a.app.copy(&[(kind, content)]).done_ns;
            let at = b.daemon.until("the image arrives", secs(10), |s| {
                let all = s
                    .stages
                    .values()
                    .flatten()
                    .filter(|(s, _)| *s == Stage::Written);
                (s.writes() > before).then(|| all.map(|(_, at)| *at).max().unwrap())
            });
            times.push(between(copied, at));
        }
        let (len, _) = b.has("public.png").expect("an image");
        times.sort_by(f64::total_cmp);
        r.info(format!("{what}, its size as PNG"), len as f64 / 1e6, "MB");
        r.info(
            format!("{what}, copy to clipboard, p50"),
            percentile(&times, 50),
            "ms",
        );
        r.info(format!("{what}, copy to clipboard, worst"), times[9], "ms");
    }
}

pub fn formats(r: &mut Report) {
    let (mut a, mut b) = two(50);
    let say = |s: &str| Content::Text(s.into());
    // Both ways, with everything an app may offer.
    for round in 0..3 {
        let text = format!("round {round}\nü ");
        let html = format!("<b>round {round}</b>");
        a.app.copy(&[
            (TEXT, say(&text)),
            ("public.html", say(&html)),
            ("public.rtf", say("{\\rtf1}")),
        ]);
        b.pastes(&text, 5000);
        for name in [TEXT, "public.rtf"] {
            assert_eq!(b.has(name), a.has(name), "{name}");
        }
        let (len, _) = b.has("public.html").expect("HTML as well");
        assert_eq!(len, html.len() + "<meta charset=\"utf-8\">".len());
        std::mem::swap(&mut a, &mut b);
    }
    r.passed("text, HTML and RTF, both ways");

    for marker in [
        "org.nspasteboard.ConcealedType",
        "org.nspasteboard.TransientType",
    ] {
        a.app.copy(&[(marker, say("")), (TEXT, say("hunter2"))]);
        std::thread::sleep(ms(200));
    }
    a.app.act(Act::CopyFiles(vec!["/tmp/some file".into()]));
    a.daemon.until("it says why", secs(5), |s| {
        let mut all = s.view.as_ref()?.notices.iter();
        all.any(|n| {
            n.kind
                == NoticeKind::NotSent {
                    why: NotSent::Files,
                }
        })
        .then_some(())
    });
    let sent = b.daemon.look(Story::writes);
    a.app.copy_text("harmless");
    b.pastes("harmless", 5000);
    assert_eq!(
        b.daemon.look(Story::writes),
        sent + 1,
        "something private was sent"
    );
    r.passed("passwords, passing things and files stay");
}

pub fn a_stuck_app(r: &mut Report) {
    let (mut a, mut b) = two(100);
    let mut times = Vec::new();
    for round in 0..3 {
        let since = now();
        a.app.act(Act::Promise {
            names: vec![TEXT.into()],
            after_ms: None,
            mark: None,
        });
        // In the middle of waiting for it.
        std::thread::sleep(ms(500));
        let text = format!("meanwhile {round}");
        let copied = b.app.copy_text(&text).done_ns;
        // Looking would hang as well, until something else is there.
        let written = a.counts().0;
        let there = a.daemon.until("it arrives", secs(5), |s| {
            let all = s
                .stages
                .values()
                .flatten()
                .filter(|(s, _)| *s == Stage::Written);
            (all.count() > written).then(now)
        });
        times.push(between(copied, there));
        assert!(beside(&a.app).act(wait_for(&text, 1000)).well);
        a.daemon.until("it says why", secs(5), |s| {
            let mut all = s.view.as_ref()?.notices.iter();
            all.any(|n| {
                n.kind
                    == NoticeKind::NotSent {
                        why: NotSent::AppDidNotAnswer,
                    }
            })
            .then_some(())
        });
        // Long enough for a heartbeat to have been missed.
        std::thread::sleep(secs(4));
        for (x, y) in [(&a, &b), (&b, &a)] {
            let lost = x
                .daemon
                .look(|s| s.shown_since(y.daemon.id, since, |s| s != DeviceState::Connected));
            assert_eq!(lost, None, "{} was shown as gone", y.daemon.name);
        }
        a.app.die();
        // And it can copy again.
        let text = format!("afterwards {round}");
        a.app.copy_text(&text);
        b.pastes(&text, 2000);
    }
    r.worst(
        "a clip for a device whose app is stuck",
        &times,
        limits(2200.0, 3000.0),
    );
    r.passed("nobody was shown as gone meanwhile");
}

pub fn copies_without_a_break(r: &mut Report) {
    let set = std::env::var("CLIPPOND_STRESS_SECS")
        .ok()
        .and_then(|s| s.parse().ok());
    let time: u64 = set.unwrap_or(20);
    let (mut a, mut b) = two(100);
    let helpers = [a.helper(), b.helper()];
    let times = time * 50;
    a.app.begin(&Act::Flood {
        every_ms: 20,
        times,
    });
    let last = b
        .app
        .act(wait_for(&format!("flood {times}"), (time + 10) * 1000))
        .done_ns;
    let copied = a.app.finish().done_ns;
    assert_eq!([a.helper(), b.helper()], helpers, "a helper crashed");
    r.info(
        format!("{time} s of copying every 20 ms, the last one"),
        between(copied, last),
        "ms",
    );
    r.info(
        "  clips that got across",
        b.daemon.look(Story::writes) as f64,
        "",
    );
    r.passed("no crash, and the last clip was not lost");
}

pub fn crashes(r: &mut Report) {
    let (mut a, mut b) = two(100);
    let (written, _) = b.counts();
    // A helper dies, and nobody notices.
    let helper = a.helper();
    // SAFETY: no preconditions, and the process is one of ours.
    assert_eq!(unsafe { libc::kill(helper, libc::SIGKILL) }, 0);
    a.app.copy_text("without a helper");
    let there = b.pastes("without a helper", 3000);
    r.info(
        "helper killed, then a copy arrives after",
        there.done_ns.saturating_sub(there.began_ns) as f64 / 1e6,
        "ms",
    );
    b.app.copy_text("back again");
    a.pastes("back again", 3000);
    let id = a
        .daemon
        .look(|s| s.view.as_ref().unwrap().last.as_ref().unwrap().id);
    b.daemon.until("it is shown as delivered", secs(5), |s| {
        s.first_delivery(id, a.daemon.id, |d| *d == Delivery::OnClipboard)
    });
    // The daemon dies, and takes its helper along.
    let helper = a.helper();
    let killed = std::time::Instant::now();
    let again = a.daemon.kill();
    // SAFETY: signal 0 does nothing.
    while unsafe { libc::kill(helper, 0) } == 0 {
        assert!(killed.elapsed() < secs(1), "the helper outlived its daemon");
        std::thread::sleep(ms(1));
    }
    r.info(
        "daemon killed, its helper is gone after",
        killed.elapsed().as_secs_f64() * 1e3,
        "ms",
    );
    // It finds its own last clip there, and doesn't take it for a new copy.
    let daemon = again.start();
    meet(&[&daemon, &b.daemon]);
    std::thread::sleep(secs(1));
    assert_eq!(b.counts().0, written + 1, "an old clip was sent again");
    a.app.copy_text("alive");
    b.pastes("alive", 3000);
    r.passed("everything works after each");
}

/// What the user copied while the app was off is newer than what another device
/// has, and is still there after the start. The device hears of the older clip
/// long before its helper has looked at the clipboard.
pub fn copied_while_off(r: &mut Report) {
    let (mut a, b) = two(100);
    let Side {
        daemon: mut b_daemon,
        app: mut b_app,
    } = b;
    for (how, signal) in [("SIGTERM", libc::SIGTERM), ("SIGKILL", libc::SIGKILL)] {
        for round in 0..5 {
            b_daemon.process.signal(signal);
            b_daemon.process.wait(secs(5));
            let off = b_daemon.kill();
            let older = format!("{how} {round}, older");
            let noticed = a.daemon.look(|s| s.copies.len());
            a.app.copy_text(&older);
            let id = a.daemon.until("the copy is noticed", secs(5), |s| {
                s.copies.get(noticed).map(|(id, _)| *id)
            });
            std::thread::sleep(ms(450));
            let newer = format!("{how} {round}, newer");
            b_app.copy_text(&newer);
            b_daemon = off.start();
            meet(&[&a.daemon, &b_daemon]);
            // One that is wrongly taken arrives within milliseconds.
            std::thread::sleep(ms(1500));
            assert!(b_app.act(wait_for(&newer, 0)).well, "{newer} is lost");
            assert_eq!(b_daemon.look(Story::writes), 0, "{how} {round}");
            let told = a
                .daemon
                .look(|s| s.first_delivery(id, b_daemon.id, |d| *d == Delivery::OnClipboard));
            assert_eq!(told, None, "{older} was called delivered");
        }
        r.passed(format!("{how}: 5 newer copies kept"));
    }
    // And it is no deaf device that keeps them.
    a.app.copy_text("the newest");
    assert!(b_app.act(wait_for("the newest", 3000)).well);
    r.passed("the next copy arrives");
}
