//! What goes wrong between devices, and how soon each side is honest about it.

use crate::{
    lab::*,
    report::{Limits, Report, limits},
};
use clippond_core::{
    api::{Command, Delivery, DeviceState},
    net::PathClass,
};
use std::time::Duration;

/// Until "Connected" is no longer claimed.
const NOTICED_IDLE: Limits = limits(5000.0, 7000.0);
const NOTICED_SENDING: Limits = limits(1500.0, 2000.0);
const BACK: Limits = limits(1000.0, 2000.0);
const ROUNDS: usize = 3;

const NOT_CONNECTED: fn(DeviceState) -> bool = |s| s != DeviceState::Connected;
const CONNECTED: fn(DeviceState) -> bool = |s| s == DeviceState::Connected;
/// The connection itself has been given up.
const GIVEN_UP: fn(DeviceState) -> bool =
    |s| matches!(s, DeviceState::Reconnecting | DeviceState::NotReachable);

impl Daemon {
    /// Milliseconds from `since` until the view showed `other` in such a state.
    fn sees(&self, other: &Daemon, since: u64, f: fn(DeviceState) -> bool, what: &str) -> f64 {
        let at = self.until(what, secs(15), |s| s.shown_since(other.id, since, f));
        between(since, at)
    }

    /// The same for the end of "Connected", which `status` must agree with.
    fn loses(&self, other: &Daemon, since: u64, what: &str) -> f64 {
        let took = self.sees(other, since, NOT_CONNECTED, what);
        assert!(
            !self.says_connected(other),
            "status still says {} is connected",
            other.name
        );
        took
    }

    /// Nobody here is told that `other` is connected, and hasn't been since it
    /// was found out.
    fn stays_honest(&self, other: &Daemon, since: u64) {
        assert!(
            !self.says_connected(other),
            "status says that {} is connected",
            other.name
        );
        let gone = self.look(|s| s.shown_since(other.id, since, NOT_CONNECTED));
        let back = self.look(|s| s.shown_since(other.id, gone.unwrap(), CONNECTED));
        assert_eq!(back, None, "{} was shown as connected again", other.name);
    }

    /// Nobody here is told that `other` has the clip.
    fn claims_no_delivery(&self, c: &Copied, other: &Daemon) {
        let shown = self.look(|s| s.shown_delivered(c.id, other.id));
        assert_eq!(shown, None, "shown as delivered, which it can't be");
        let status = self.status_of(&format!("  {}: ", other.name));
        assert!(
            !["received", "on its clipboard"].contains(&&*status),
            "status: {status}"
        );
    }
}

fn worst(rounds: &[f64]) -> f64 {
    rounds.iter().copied().fold(0.0, f64::max)
}

/// Clips still go both ways, once each, and are shown as delivered when they
/// are and not sooner.
fn works(a: &Daemon, b: &Daemon) {
    for (from, to) in [(a, b), (b, a)] {
        assert!(
            from.says_connected(to),
            "status says that {} is not connected",
            to.name
        );
        let c = from.copy_text(format!("from {} at {}", from.name, now()));
        let written = to.receives(&c, secs(5));
        assert_eq!(to.times_written(&c), 1);
        let shown = from.until("it is shown as delivered", secs(5), |s| {
            s.first_delivery(c.id, to.id, |d| *d == Delivery::OnClipboard)
        });
        assert!(shown >= written, "shown as on the clipboard before it was");
        assert_eq!(
            from.status_of(&format!("  {}: ", to.name)),
            "on its clipboard"
        );
    }
}

pub fn frozen_while_idle(r: &mut Report) {
    let (a, b) = (Daemon::start("alpha"), Daemon::start("beta"));
    pair(&a, &b);
    let mut dice = Dice::new("frozen-idle");
    let (mut noticed, mut given_up, mut back) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..ROUNDS {
        // Anywhere between two heartbeats.
        std::thread::sleep(ms(500 + dice.below(3000)));
        b.process.signal(libc::SIGSTOP);
        let frozen = now();
        noticed.push(a.loses(&b, frozen, "the frozen device is noticed"));
        given_up.push(a.sees(&b, frozen, GIVEN_UP, "the frozen device is given up"));
        std::thread::sleep(ms(dice.below(2000)));
        a.stays_honest(&b, frozen);
        b.process.signal(libc::SIGCONT);
        back.push(a.sees(&b, now(), CONNECTED, "it is connected again"));
        works(&a, &b);
    }
    r.worst(
        "kill -STOP while idle: \"Connected\" gone",
        &noticed,
        NOTICED_IDLE,
    );
    r.info(
        "kill -STOP while idle: connection dropped",
        worst(&given_up),
        "ms",
    );
    r.worst("kill -CONT: connected again", &back, BACK);
}

pub fn frozen_while_sending(r: &mut Report) {
    let (a, b) = (Daemon::start("alpha"), Daemon::start("beta"));
    pair(&a, &b);
    let mut dice = Dice::new("frozen-sending");
    let (mut noticed, mut given_up, mut back) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..ROUNDS {
        std::thread::sleep(ms(500 + dice.below(3000)));
        b.process.signal(libc::SIGSTOP);
        let c = a.copy_text(format!("into the void {i}"));
        noticed.push(a.loses(&b, c.at, "the frozen device is noticed"));
        given_up.push(a.sees(&b, c.at, GIVEN_UP, "the frozen device is given up"));
        std::thread::sleep(ms(dice.below(2000)));
        a.stays_honest(&b, c.at);
        a.claims_no_delivery(&c, &b);
        b.process.signal(libc::SIGCONT);
        let resumed = now();
        back.push(a.sees(&b, resumed, CONNECTED, "it is connected again"));
        // What was copied meanwhile is not lost.
        b.receives(&c, secs(5));
        a.until("it is shown as delivered", secs(5), |s| {
            s.shown_delivered(c.id, b.id)
        });
        works(&a, &b);
        assert_eq!(b.times_written(&c), 1);
    }
    r.worst(
        "kill -STOP while sending: \"Connected\" gone",
        &noticed,
        NOTICED_SENDING,
    );
    r.info(
        "kill -STOP while sending: connection dropped",
        worst(&given_up),
        "ms",
    );
    r.worst("kill -CONT: connected again", &back, BACK);
    r.passed("the clip arrived afterwards, once, and was not shown as delivered before");
}

pub fn crash_and_return(r: &mut Report) {
    let a = Daemon::start("alpha");
    let mut b = Daemon::start("beta");
    pair(&a, &b);
    let mut dice = Dice::new("crash");
    let (mut lost, mut up, mut back) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..10 {
        b.process.signal(libc::SIGKILL);
        let killed = now();
        lost.push(a.loses(&b, killed, "the crash is noticed"));
        std::thread::sleep(ms(dice.below(1500)));
        a.stays_honest(&b, killed);
        let mut again = b.kill();
        let old = again.port;
        while again.port == old {
            again.port = free_port();
        }
        let started = now();
        b = again.start();
        up.push(between(started, now()));
        back.push(a.sees(&b, started, CONNECTED, "it is connected again"));
        works(&a, &b);
    }
    r.worst("kill -9: noticed", &lost, NOTICED_SENDING);
    // Tells a slow start apart from a slow connection.
    r.info("restarted on a new port: running, worst", worst(&up), "ms");
    r.worst("restarted on a new port: connected again", &back, BACK);
}

/// Every device moves to a new port at once, so no address they saved works.
pub fn found_by_mdns_alone(r: &mut Report) {
    let start = |name: &&str| Setup::new(name).with("--mdns", "loopback").start();
    let mut all: Vec<_> = ["alpha", "beta", "gamma"].iter().map(start).collect();
    let window = Pairing::open(&all[0].dir);
    let nearby = |s: &Story| {
        let near = s.view.as_ref()?.nearby.iter().find(|n| n.name == "alpha")?;
        Some(near.key.clone())
    };
    let key = all[1].until("alpha is nearby", secs(5), nearby);
    all[1].order(Command::PairWithCode {
        target: key,
        code: window.code.clone(),
    });
    assert_eq!(window.done(), "Paired with beta.");
    r.passed("paired by code with a device from the nearby list");
    let gone = |s: &Story| nearby(s).is_none().then_some(());
    all[2].until("alpha is not nearby any more", secs(5), gone);
    pair(&all[0], &all[2]);
    meet(&all.iter().collect::<Vec<_>>());

    let mut times = Vec::new();
    for _ in 0..3 {
        // All are gone before the first returns.
        let stopped: Vec<_> = all.drain(..).map(Daemon::kill).collect();
        let began = now();
        for mut s in stopped {
            let old = s.port;
            while s.port == old {
                s.port = free_port();
            }
            all.push(s.start());
        }
        meet(&all.iter().collect::<Vec<_>>());
        times.push(between(began, now()));
    }
    let clip = all[2].copy_text("found again");
    all[0].receives(&clip, secs(2));
    all[1].receives(&clip, secs(2));
    r.worst(
        "all three on new ports: started and connected",
        &times,
        BACK,
    );
}

/// The network swallows everything, and closes nothing.
pub fn silent_cut_while_idle(r: &mut Report) {
    let noticed = silent_cut(r, |a, b, cut| {
        // Neither side has a reason to look.
        let what = "the cut is noticed";
        (a.loses(b, cut, what).max(b.loses(a, cut, what)), None)
    });
    r.worst(
        "silent cut while idle: \"Connected\" gone, both sides",
        &noticed,
        NOTICED_IDLE,
    );
}

pub fn silent_cut_while_sending(r: &mut Report) {
    let noticed = silent_cut(r, |a, b, cut| {
        let c = a.copy_text(format!("lost on the way {cut}"));
        (a.loses(b, c.at, "the cut is noticed"), Some(c))
    });
    r.worst(
        "silent cut while sending: \"Connected\" gone",
        &noticed,
        NOTICED_SENDING,
    );
}

/// `during` says how long the cut took to be noticed, and what was copied then.
fn silent_cut(
    r: &mut Report,
    during: impl Fn(&Daemon, &Daemon, u64) -> (f64, Option<Copied>),
) -> Vec<f64> {
    let proxy = Proxy::start();
    let a = proxy.device("alpha", &["lan"]).start();
    let b = proxy.device("beta", &["lan"]).start();
    pair(&a, &b);
    let mut dice = Dice::new("silent-cut");
    let (mut times, mut back) = (Vec::new(), Vec::new());
    for _ in 0..ROUNDS {
        std::thread::sleep(ms(500 + dice.below(2500)));
        proxy.tell("mode lan dropping");
        let cut = now();
        let (noticed, copied) = during(&a, &b, cut);
        times.push(noticed);
        for (x, y) in [(&a, &b), (&b, &a)] {
            x.sees(y, cut, GIVEN_UP, "the connection is dropped");
        }
        // Long enough for several attempts to be swallowed as well.
        let lasts = ms(5000 + dice.below(3000));
        std::thread::sleep(lasts.saturating_sub(Duration::from_nanos(now() - cut)));
        a.stays_honest(&b, cut);
        b.stays_honest(&a, cut);
        if let Some(c) = copied {
            a.claims_no_delivery(&c, &b);
        }
        proxy.tell("mode lan open");
        back.push(a.sees(&b, now(), CONNECTED, "it is connected again"));
        meet(&[&a, &b]);
        works(&a, &b);
    }
    // Nobody is told that the network works again, so it takes until the next
    // attempt.
    r.worst("line restored: connected again", &back, BACK);
    times
}

pub fn lan_breaks(r: &mut Report) {
    lan_to_vpn(r, "down", "LAN breaks");
}
pub fn lan_goes_silent(r: &mut Report) {
    lan_to_vpn(r, "dropping", "LAN goes silent");
}

fn lan_to_vpn(r: &mut Report, mode: &str, how: &str) {
    let proxy = Proxy::start();
    let a = proxy.device("alpha", &["lan", "vpn"]).start();
    let b = proxy.device("beta", &["lan", "vpn"]).start();
    // Long enough for a clip to be caught halfway.
    proxy.tell("delay lan 10");
    proxy.tell("delay vpn 20");
    pair(&a, &b);
    let mut times = Vec::new();
    for i in 0..ROUNDS {
        for d in [&a, &b] {
            // Rather than wait for the next look at the spare.
            d.order(Command::NetworkChanged);
        }
        for (x, y) in [(&a, &b), (&b, &a)] {
            x.until("the LAN is in use", secs(10), |s| {
                (s.device(&y.name)?.path == Some(PathClass::Lan)).then_some(())
            });
        }
        // Until extra connections from that have been sorted out.
        std::thread::sleep(ms(500));
        let start = now();
        let c = a.copy_text(format!("on the move {how} {i}"));
        std::thread::sleep(ms(3));
        proxy.tell(&format!("mode lan {mode}"));
        times.push(between(c.at, b.receives(&c, secs(5))));
        // The LAN's connections are given up in this time.
        std::thread::sleep(secs(3));
        assert_eq!(b.times_written(&c), 1);
        a.until("the VPN is in use", secs(5), |s| {
            (s.device(&b.name)?.path == Some(PathClass::Vpn)).then_some(())
        });
        // Neither in the events nor on screen, where it could be too short to see.
        let of_b = |all: &[(_, _, u64)]| {
            all.iter()
                .any(|(d, s, at)| *d == b.id && *at >= start && GIVEN_UP(*s))
        };
        assert!(
            !a.look(|s| of_b(&s.states) || of_b(&s.shown)),
            "it lost touch"
        );
        assert!(a.status_of("beta  ").starts_with("Connected over VPN"));
        works(&a, &b);
        proxy.tell("mode lan open");
    }
    r.worst(
        &format!("{how} mid-clip: clip arrived over VPN"),
        &times,
        limits(500.0, 500.0),
    );
    r.passed("each clip arrived once, and contact was never lost");
}
