//! Peers and networks that freeze, vanish, come back and change.

use crate::*;
use clippond_clipboard::{Flags, fake::Behaviour};
use clippond_core::{net::PathClass, testing::Mode};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// How fast a silent peer is noticed, idle and while sending.
async fn goes_silent(mode: Mode) {
    let (_lab, a, b) = pair_up().await;
    // Anywhere in the heartbeat's cycle.
    sleep(ms(noise(seed())() % 3000)).await;
    b.host.set_mode(mode);
    let took = a.until_lost(&b, secs(5)).await;
    println!("{mode:?}, idle: noticed after {took:?}");
    a.until_state(&b, DeviceState::Reconnecting, secs(5) - took)
        .await;
    assert_eq!(a.sees(&b).path, None);
    a.until_state(&b, DeviceState::NotReachable, secs(21)).await;
    let reason = a.sees(&b).reason.unwrap();
    assert!(reason.contains("beta isn't answering"), "{reason}");

    b.host.set_mode(Mode::Open);
    let back = a.until_state(&b, DeviceState::Connected, ms(1100)).await;
    println!("{mode:?}: back after {back:?}");
    b.until_state(&a, DeviceState::Connected, ms(100)).await;
    sleep(secs(1)).await;

    b.host.set_mode(mode);
    a.copy("into the void");
    let took = a.until_lost(&b, ms(1500)).await;
    println!("{mode:?}, sending: noticed after {took:?}");
    a.until_state(&b, DeviceState::Reconnecting, ms(1501) - took)
        .await;
    assert_eq!(a.delivery(&b), Some(Delivery::Waiting));
    sleep(secs(10)).await;
    b.host.set_mode(Mode::Open);
    b.until_text("into the void", secs(13)).await;
    a.until_delivery(&b, Delivery::OnClipboard, secs(1)).await;
    sleep(secs(30)).await;
    assert_eq!(b.arrivals(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_frozen_peer_is_noticed() {
    goes_silent(Mode::Frozen).await;
}

#[tokio::test(start_paused = true)]
async fn a_silent_cut_is_noticed() {
    goes_silent(Mode::Dropping).await;
}

#[tokio::test(start_paused = true)]
async fn a_short_freeze_only_shows_as_checking() {
    let (_lab, a, b) = pair_up().await;
    b.host.set_mode(Mode::Frozen);
    a.send(Command::Probe);
    let took = a.until_state(&b, DeviceState::Checking, secs(1)).await;
    assert!(took >= ms(600), "{took:?}");
    assert!(a.sees(&b).reason.is_some());
    sleep(ms(300)).await;
    b.host.set_mode(Mode::Open);
    a.until_state(&b, DeviceState::Connected, ms(50)).await;
}

#[tokio::test(start_paused = true)]
async fn an_idle_connection_stays_up() {
    let (_lab, a, b) = pair_up().await;
    let dials = a.host.dials() + b.host.dials();
    let mut events = a.engine.events();
    sleep(secs(3600)).await;
    assert_eq!(a.sees(&b).state, DeviceState::Connected);
    assert_eq!(a.host.dials() + b.host.dials(), dials);
    assert!(events.try_recv().is_err(), "the state never changed");
}

#[tokio::test(start_paused = true)]
async fn a_crashed_peer_returns_on_a_new_port_within_a_second() {
    let (lab, a, b) = pair_up().await;
    a.copy("kept");
    b.until_text("kept", ms(50)).await;
    b.host.power_off();
    a.until_lost(&b, ms(50)).await;
    sleep(secs(60)).await;
    let b = lab.start_with(1, 0, |c| c.listen.set_port(50_123)).await;
    let took = a.until_state(&b, DeviceState::Connected, secs(1)).await;
    println!("back after {took:?}");
    // It has forgotten the clip, which is a minute old, so it gets it again.
    b.until_text("kept", secs(1)).await;
    // The new port has been learned: A finds it alone after a cut.
    a.copy("x");
    b.until_text("x", ms(50)).await;
    assert_eq!(b.arrivals(), 2);
}

#[tokio::test(start_paused = true)]
async fn eight_hours_away() {
    for mode in [Mode::Down, Mode::Dropping] {
        let (_lab, a, b) = pair_up().await;
        b.host.set_mode(mode);
        sleep(secs(8 * 3600) + ms(noise(seed())() % 10_000)).await;
        assert_eq!(a.sees(&b).state, DeviceState::NotReachable);
        b.host.set_mode(Mode::Open);
        let took = a.until_state(&b, DeviceState::Connected, secs(10)).await;
        println!("{mode:?}: back after {took:?}");
        a.copy("welcome back");
        b.until_text("welcome back", secs(1)).await;
    }
}

/// Nobody tells either side that it works again.
#[tokio::test(start_paused = true)]
async fn a_line_that_works_again_is_used_within_a_second() {
    let (lab, a, b) = pair_up().await;
    let line = lab.net.route(ALPHA[0], BETA[0]);
    line.set_delay(ms(5));
    let mut next = noise(seed());
    for mode in [Mode::Dropping, Mode::Down] {
        let mut worst = Duration::ZERO;
        for i in 0..50 {
            // Longer than a connection needs to count as a working one.
            sleep(secs(6)).await;
            line.set_mode(mode);
            line.cut();
            a.until_lost(&b, secs(6)).await;
            sleep(ms(500 * i + next() % 500)).await;
            line.set_mode(Mode::Open);
            let back = a.until_state(&b, DeviceState::Connected, ms(1200)).await;
            b.until_state(&a, DeviceState::Connected, ms(100)).await;
            worst = worst.max(back);
        }
        println!("{mode:?}: connected again after {worst:?} at worst");
    }
}

/// They would hang for seconds more, or bring spare connections one by one.
#[tokio::test(start_paused = true)]
async fn the_first_attempt_that_succeeds_ends_the_others() {
    let (lab, a, b) = pair_up().await;
    let line = lab.net.route(ALPHA[0], BETA[0]);
    sleep(secs(6)).await;
    line.set_mode(Mode::Dropping);
    line.cut();
    a.until_lost(&b, secs(6)).await;
    let mut most = 0;
    for _ in 0..30 {
        sleep(ms(100)).await;
        most = most.max(a.host.dialling());
    }
    assert_eq!(most, 3);
    line.set_mode(Mode::Open);
    a.until_state(&b, DeviceState::Connected, ms(1100)).await;
    b.until_state(&a, DeviceState::Connected, ms(100)).await;
    sleep(ms(100)).await;
    assert_eq!((a.host.dialling(), b.host.dialling()), (0, 0));
}

/// The first half minute is the only one that costs more than it used to.
#[tokio::test(start_paused = true)]
async fn a_device_that_is_away_costs_few_dials() {
    #[derive(PartialEq, Debug)]
    enum How {
        Eager,
        Never,
        OnBattery,
    }
    for mode in [Mode::Dropping, Mode::Down] {
        let mut seen = Vec::new();
        for how in [How::Never, How::OnBattery, How::Eager] {
            let lab = Lab::new(&["alpha", "beta"], false);
            let a = lab
                .start_with(0, 0, |c| {
                    if how == How::Never {
                        c.timings.eager_for = Duration::ZERO;
                    }
                })
                .await;
            let on_battery = how == How::OnBattery;
            a.send(Command::OnBattery { on_battery });
            let b = lab.start(1).await;
            a.until_state(&b, DeviceState::Connected, secs(2)).await;
            sleep(secs(60)).await;
            let line = lab.net.route(ALPHA[0], BETA[0]);
            line.set_mode(mode);
            line.cut();
            a.until_lost(&b, secs(20)).await;
            let (start, before) = (Instant::now(), a.host.dials());
            let mut dials = Vec::new();
            for after in [10, 60, 3600] {
                tokio::time::sleep_until(start + secs(after)).await;
                dials.push(a.host.dials() - before);
            }
            println!("{mode:?}, {how:?}: {dials:?} dials after 10 s, a minute and an hour");
            match how {
                How::Eager => {
                    assert!((9..=14).contains(&dials[0]), "{dials:?}");
                    assert!((29..=45).contains(&dials[1]), "{dials:?}");
                }
                _ => assert!(dials[0] <= 7 && dials[1] <= 13, "{dials:?}"),
            }
            seen.push(dials[2]);
        }
        let (least, most) = (seen.iter().min().unwrap(), seen.iter().max().unwrap());
        assert!(*most <= 440 && most - least <= 50, "{seen:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn there_is_no_haste_after_a_goodbye() {
    let (_lab, a, b) = pair_up().await;
    sleep(secs(10)).await;
    b.send(Command::Shutdown);
    a.until_state(&b, DeviceState::NotReachable, secs(1)).await;
    let before = a.host.dials();
    sleep(secs(60)).await;
    let dials = a.host.dials() - before;
    println!("{dials} dials in the first minute");
    assert!((5..=8).contains(&dials), "{dials}");
}

/// Whatever the settings say.
#[tokio::test(start_paused = true)]
async fn three_attempts_at_a_time_are_enough() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab
        .start_with(0, 0, |c| c.timings.eager_every = ms(100))
        .await;
    sleep(secs(12)).await;
    // Nobody answers, and each gives up after 3 s.
    let dials = a.host.dials();
    println!("{dials} dials in 12 s");
    assert!((9..=18).contains(&dials), "{dials}");
}

#[tokio::test(start_paused = true)]
async fn a_thousand_failed_dials_and_then_success() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start(0).await;
    // Never dials itself, so success has to come from A.
    let b_host = lab.host(1);
    while a.host.dials() < 1000 {
        sleep(secs(60)).await;
    }
    assert_eq!(a.view().devices[0].state, DeviceState::NotReachable);
    b_host.power_off();
    let b = lab.start(1).await;
    a.until_state(&b, DeviceState::Connected, secs(10)).await;
    a.copy("at last");
    b.until_text("at last", secs(1)).await;
}

/// The LAN fails while a clip is on it, and the VPN takes over.
async fn lan_fails(mode: Mode) {
    let lab = Lab::new(&["alpha", "beta"], true);
    let d = lab.all().await;
    let (a, b) = (&d[0], &d[1]);
    let lan = lab.net.route(ALPHA[0], BETA[0]);
    let vpn = lab.net.route(ALPHA[1], BETA[1]);
    lan.set_delay(ms(3));
    vpn.set_delay(ms(20));
    sleep(secs(60)).await;
    assert_eq!(a.sees(b).path, Some(PathClass::Lan));
    let mut events = a.engine.events();
    lan.set_mode(mode);
    a.copy("on the move");
    let took = b.until_text("on the move", ms(500)).await;
    println!("{mode:?}: arrived after {took:?}");
    sleep(secs(10)).await;
    assert_eq!(b.arrivals(), 1);
    assert_eq!(a.sees(b).path, Some(PathClass::Vpn));
    while let Ok(e) = events.try_recv() {
        assert!(
            !matches!(e, Event::DeviceState { .. }),
            "it never seemed disconnected"
        );
    }
    // And back again, by itself.
    lan.set_mode(Mode::Open);
    a.until("the LAN", secs(35), |v| {
        v.devices[0].path == Some(PathClass::Lan)
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_lan_breaks_under_a_clip() {
    lan_fails(Mode::Down).await;
}

#[tokio::test(start_paused = true)]
async fn the_lan_goes_silent_under_a_clip() {
    lan_fails(Mode::Dropping).await;
}

#[tokio::test(start_paused = true)]
async fn a_slow_lan_does_not_beat_a_quick_vpn() {
    let lab = Lab::new(&["alpha", "beta"], true);
    lab.net.route(ALPHA[0], BETA[0]).set_delay(ms(80));
    lab.net.route(ALPHA[1], BETA[1]).set_delay(ms(5));
    let d = lab.all().await;
    // Whichever came first, both have been measured by now.
    sleep(secs(10)).await;
    assert_eq!(d[0].sees(&d[1]).path, Some(PathClass::Vpn));
    d[0].copy("quick");
    d[1].until_text("quick", ms(20)).await;
}

#[tokio::test(start_paused = true)]
async fn both_dialling_at_once_leaves_one_connection_of_each_kind() {
    let lab = Lab::new(&["alpha", "beta"], true);
    let lan = lab.net.route(ALPHA[0], BETA[0]);
    let vpn = lab.net.route(ALPHA[1], BETA[1]);
    lan.set_delay(ms(10));
    vpn.set_delay(ms(10));
    // Starting together gives them every chance to cross.
    let (a, b) = tokio::join!(lab.start(0), lab.start(1));
    meet(&[&a, &b]).await;
    sleep(secs(10)).await;
    // One of the two routes also has the connection for large clips.
    assert_eq!(lan.connections() + vpn.connections(), 3);
    assert_eq!(vpn.connections().min(lan.connections()), 1);
    a.copy("fine");
    b.until_text("fine", ms(100)).await;
}

#[tokio::test(start_paused = true)]
async fn sleep_and_wake() {
    let (_lab, a, b) = pair_up().await;
    b.send(Command::WillSleep);
    a.until_state(&b, DeviceState::Asleep, ms(50)).await;
    sleep(secs(3)).await;
    a.copy("sent to a sleeper");
    sleep(secs(3)).await;
    assert_eq!(a.sees(&b).state, DeviceState::Asleep);
    b.send(Command::DidWake);
    a.until_state(&b, DeviceState::Connected, ms(500)).await;
    b.until_text("sent to a sleeper", ms(500)).await;
}

/// Whoever holds up the computer's sleep waits for this.
#[tokio::test(start_paused = true)]
async fn going_to_sleep_ends_when_the_others_know() {
    let (_lab, a, b) = pair_up().await;
    timeout(ms(200), b.engine.go_to_sleep())
        .await
        .expect("they hang up at once");
    assert_eq!(a.sees(&b).state, DeviceState::Asleep);
    b.send(Command::DidWake);
    a.until_state(&b, DeviceState::Connected, ms(500)).await;
    // Nobody hears it, and it ends all the same.
    a.host.power_off();
    timeout(ms(1100), b.engine.go_to_sleep())
        .await
        .expect("a second at most");
}

/// A phone's processor stops and goes on many times while its screen is off.
#[tokio::test(start_paused = true)]
async fn a_phone_sleeps_until_it_is_told_to_wake() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start(0).await;
    let b = lab.start_with(1, 0, |c| c.timings.sleep_limit = None).await;
    meet(&[&a, &b]).await;
    b.engine.go_to_sleep().await;
    let before = b.host.dials();
    for _ in 0..5 {
        b.clock.slept(secs(600));
        sleep(secs(60)).await;
    }
    b.send(Command::NetworkChanged);
    sleep(secs(5)).await;
    assert_eq!(b.host.dials(), before);
    assert_eq!(a.sees(&b).state, DeviceState::Asleep);
    a.copy("while it slept");
    b.send(Command::DidWake);
    b.until_text("while it slept", ms(500)).await;
}

/// A phone that has slept for `hours` while the other device was there, with a
/// clip copied two hours before it woke.
async fn slept_for(hours: u64) -> (Lab, Dev, Dev) {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start(0).await;
    let b = lab.start_with(1, 0, |c| c.timings.sleep_limit = None).await;
    meet(&[&a, &b]).await;
    b.copy("old");
    a.until_text("old", ms(50)).await;
    let route = lab.net.route("10.0.0.1", "10.0.0.2");
    if hours < 2 {
        // Apart already when it was copied.
        route.set_mode(Mode::Down);
        sleep(secs(30)).await;
        a.copy("two hours ago");
        sleep(secs((2 - hours) * 3600)).await;
    }
    b.engine.go_to_sleep().await;
    if hours > 2 {
        sleep(secs((hours - 2) * 3600)).await;
        a.copy("two hours ago");
    }
    sleep(secs(hours.min(2) * 3600)).await;
    route.set_mode(Mode::Open);
    (lab, a, b)
}

#[tokio::test(start_paused = true)]
async fn a_phone_gets_what_it_slept_through() {
    let (_lab, a, b) = slept_for(8).await;
    b.send(Command::DidWake);
    b.until_text("two hours ago", ms(500)).await;
    a.until_delivery(&b, Delivery::OnClipboard, secs(1)).await;
    b.copy("next");
    a.until_text("next", ms(50)).await;
    sleep(secs(5)).await;
    assert_eq!(b.arrivals(), 1);
}

/// Something may have been copied on the phone, which tells us nothing.
#[tokio::test(start_paused = true)]
async fn what_came_before_the_phone_was_used_waits_to_be_asked_for() {
    let (lab, a, b) = slept_for(8).await;
    let route = lab.net.route("10.0.0.1", "10.0.0.2");
    route.set_mode(Mode::Down);
    b.send(Command::DidWake);
    sleep(secs(20)).await;
    b.engine.go_to_sleep().await;
    route.set_mode(Mode::Open);
    b.send(Command::DidWake);
    b.until_state(&a, DeviceState::Connected, secs(15)).await;
    sleep(secs(5)).await;
    assert_eq!(b.text(), "old");
    assert!(b.sees(&a).has_older_clip);
}

/// Another device has something later that it shares with nobody.
#[tokio::test(start_paused = true)]
async fn a_phone_that_wakes_changes_no_other_device() {
    let lab = Lab::new(&["alpha", "beta", "gamma"], false);
    let a = lab.start(0).await;
    let b = lab.start_with(1, 0, |c| c.timings.sleep_limit = None).await;
    let c = lab.start(2).await;
    meet(&[&a, &b, &c]).await;
    b.engine.go_to_sleep().await;
    a.copy("for everybody");
    c.until_text("for everybody", ms(50)).await;
    let private = Flags {
        concealed: true,
        ..Flags::default()
    };
    c.clip.user_copy_with(ClipData::text("private"), private);
    sleep(secs(3600)).await;
    b.send(Command::DidWake);
    b.until_text("for everybody", ms(500)).await;
    sleep(secs(10)).await;
    assert_eq!(c.text(), "private");
    assert_eq!((a.arrivals(), b.arrivals(), c.arrivals()), (0, 1, 1));
}

/// The user may have copied something on the phone since, and it can't know.
#[tokio::test(start_paused = true)]
async fn a_clip_from_before_it_slept_waits_to_be_asked_for() {
    let (_lab, a, b) = slept_for(1).await;
    b.send(Command::DidWake);
    b.until_state(&a, DeviceState::Connected, secs(15)).await;
    sleep(secs(5)).await;
    assert_eq!(b.text(), "old");
    assert!(b.sees(&a).has_older_clip);
}

#[tokio::test(start_paused = true)]
async fn sleep_that_nobody_announced() {
    let (_lab, a, b) = pair_up().await;
    let before = b.host.dials();
    sleep(secs(10)).await;
    assert_eq!(b.host.dials(), before);
    // Connections look fine after waking, but may lead nowhere. B dials new
    // ones without waiting for the old ones to fail.
    b.clock.slept(secs(3600));
    sleep(ms(2100)).await;
    assert!(b.host.dials() > before);
    assert_eq!(a.sees(&b).state, DeviceState::Connected);
    assert_eq!(a.host.routes()[0].connections(), 2);
    a.copy("good morning");
    b.until_text("good morning", ms(50)).await;
}

#[tokio::test(start_paused = true)]
async fn quitting_says_goodbye() {
    let (_lab, a, b) = pair_up().await;
    b.send(Command::Shutdown);
    timeout(secs(1), b.engine.stopped())
        .await
        .expect("it stops");
    a.until_state(&b, DeviceState::NotReachable, ms(50)).await;
    assert_eq!(
        a.sees(&b).reason.as_deref(),
        Some("Clippond was closed on beta.")
    );
    let at = a.sees(&b).last_contact_ms;
    assert!(at.is_some());
}

/// The connection for images may be halfway made when the other side quits, and
/// must not look like a return.
#[tokio::test(start_paused = true)]
async fn quitting_right_after_connecting_says_goodbye() {
    for wait in 0..30 {
        let lab = Lab::new(&["alpha", "beta"], false);
        lab.net.route(ALPHA[0], BETA[0]).set_delay(ms(3));
        let (a, b) = (lab.start(0).await, lab.start(1).await);
        a.until_state(&b, DeviceState::Connected, secs(10)).await;
        sleep(ms(wait)).await;
        b.send(Command::Shutdown);
        sleep(secs(2)).await;
        let why = a.sees(&b).reason;
        assert_eq!(
            why.as_deref(),
            Some("Clippond was closed on beta."),
            "after {wait} ms"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn discovery_can_supply_an_address() {
    for (rtt, limit) in [(0, ms(500)), (90, ms(1000)), (200, ms(1000))] {
        let lab = Lab::new(&["alpha", "beta"], false);
        lab.net.route("10.0.0.1", "10.0.0.2").set_delay(ms(rtt / 2));
        // A only knows an address where nobody is.
        let nowhere = addrs(&["10.0.0.99".into()], PORT);
        let (pa, pb) = (lab.path(0), lab.path(1));
        introduce(&[(&pa, "alpha", nowhere.clone()), (&pb, "beta", nowhere)]).unwrap();
        let a = lab.start(0).await;
        let b = lab.start(1).await;
        sleep(secs(60)).await;
        assert_eq!(a.sees(&b).state, DeviceState::NotReachable);
        // The worst moment is when it has just begun to try the old address.
        let before = a.host.dials();
        while a.host.dials() == before {
            sleep(ms(1)).await;
        }
        a.engine
            .discovered("id-of-beta", addrs(&["10.0.0.2".into()], PORT));
        let took = a.until_state(&b, DeviceState::Connected, limit).await;
        println!("round trip {rtt} ms: connected {took:?} after the news");
    }
}

#[tokio::test(start_paused = true)]
async fn a_new_name_reaches_the_others() {
    let (_lab, a, b) = pair_up().await;
    b.send(Command::SetName {
        name: Some("Study".into()),
    });
    a.until("the new name", secs(1), |v| v.devices[0].name == "Study")
        .await;
}

/// Whatever waited in a connection while we were not running is as old as that.
/// Its age was worked out when it was sent, so it can't be believed.
#[tokio::test(start_paused = true)]
async fn what_arrived_during_a_long_stop_is_not_applied() {
    for announced in [false, true] {
        let (_lab, a, b) = pair_up().await;
        b.copy("before");
        a.until_text("before", ms(50)).await;
        if announced {
            // The clip is under way when the computer falls asleep, and the
            // message about waking up is slow to come.
            a.host.routes()[0].set_delay(ms(5));
        }
        a.copy("an hour ago");
        for d in [&a, &b] {
            d.clock.slept(secs(3600));
        }
        sleep(secs(20)).await;
        assert_eq!(b.text(), "before");
        assert_eq!(b.sees(&a).state, DeviceState::Connected);
        assert!(b.sees(&a).has_older_clip);
        a.copy("now");
        b.until_text("now", ms(50)).await;
    }
}

/// Only this process stood still. The other side is not to blame, and its clip
/// is young enough to be given again.
#[tokio::test(start_paused = true)]
async fn after_a_short_stop_everything_is_compared_afresh() {
    let (_lab, a, b) = pair_up().await;
    a.copy("meanwhile");
    b.clock.slept(secs(20));
    b.until_text("meanwhile", secs(3)).await;
    sleep(secs(30)).await;
    assert_eq!(
        (b.arrivals(), a.delivery(&b)),
        (1, Some(Delivery::OnClipboard))
    );
}

/// An open window is drawn again for each view, and a menu bar app is always
/// open.
#[tokio::test(start_paused = true)]
async fn an_idle_device_publishes_nothing_new() {
    let lab = Lab::new(&["alpha", "beta"], true);
    let d = lab.all().await;
    let mut next = noise(seed());
    let route = d[0].host.routes().remove(0);
    sleep(secs(60)).await;
    let mut views = d[0].engine.view();
    views.mark_unchanged();
    let mut count = 0;
    let end = Instant::now() + secs(3600);
    while Instant::now() < end {
        // As jittery as a real network.
        route.set_delay(Duration::from_micros(next() % 900));
        sleep(ms(700)).await;
        if views.has_changed().unwrap() {
            views.mark_unchanged();
            count += 1;
        }
    }
    println!("{count} views in an idle hour");
    assert!(count <= 5, "{count} views");
    // What it shows is still true.
    let contact = d[0].sees(&d[1]).last_contact_ms.unwrap();
    d[1].host.set_mode(Mode::Dropping);
    let lost = d[0].clock.wall_ms();
    d[0].until_state(&d[1], DeviceState::NotReachable, secs(30))
        .await;
    let last = d[0].sees(&d[1]).last_contact_ms.unwrap();
    assert!(
        last > contact && lost.abs_diff(last) < 4000,
        "{contact} {lost} {last}"
    );
}

/// With a clip on it, a lost connection hands over at once. The hedge would
/// take 300 ms.
#[tokio::test(start_paused = true)]
async fn a_clip_moves_as_soon_as_its_connection_is_lost() {
    let lab = Lab::new(&["alpha", "beta"], true);
    let d = lab.all().await;
    let (a, b) = (&d[0], &d[1]);
    let lan = lab.net.route(ALPHA[0], BETA[0]);
    lab.net.route(ALPHA[1], BETA[1]).set_delay(ms(5));
    sleep(secs(60)).await;
    assert_eq!(a.sees(b).path, Some(PathClass::Lan));
    lan.set_mode(Mode::Dropping);
    a.copy("on the move");
    sleep(ms(20)).await;
    assert_eq!(b.text(), "");
    lan.set_mode(Mode::Down);
    let took = b.until_text("on the move", ms(100)).await;
    println!("arrived {took:?} after the cut");
    assert_eq!(b.arrivals(), 1);
}

/// The clipboard is slow, and when it is done the connection has gone.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_finds_another_way_back() {
    let lab = Lab::new(&["alpha", "beta"], true);
    let mut d = Vec::new();
    for i in 0..2 {
        d.push(
            lab.start_with(i, 0, |c| {
                c.inline_clipboard = None;
                // Heartbeats would tell alpha as well, but only later.
                c.timings.ping_every = secs(30);
            })
            .await,
        );
    }
    let (a, b) = (&d[0], &d[1]);
    meet(&[a, b]).await;
    sleep(ms(500)).await;
    let path = a.sees(b).path;
    let at = usize::from(path == Some(PathClass::Vpn));
    b.clip.set_behaviour(Behaviour {
        write_delay: ms(300),
        ..Default::default()
    });
    a.copy("slowly");
    a.until_delivery(b, Delivery::Received, secs(1)).await;
    lab.net.route(ALPHA[at], BETA[at]).set_mode(Mode::Down);
    let took = a.until_delivery(b, Delivery::OnClipboard, secs(2)).await;
    println!("confirmed after {took:?}");
}

/// After the user comes back, a dead connection must not look alive for the
/// 5 s that an idle one may take.
#[tokio::test(start_paused = true)]
async fn a_probe_gives_an_answer_quickly() {
    for command in [Command::Probe, Command::NetworkChanged] {
        let (_lab, a, b) = pair_up().await;
        sleep(ms(1000)).await;
        b.host.set_mode(Mode::Dropping);
        a.send(command);
        let took = a.until_lost(&b, ms(1600)).await;
        a.until_state(&b, DeviceState::Reconnecting, ms(1600) - took)
            .await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_missing_spare_is_looked_for_at_a_calm_pace() {
    let lab = Lab::new(&["alpha", "beta"], true);
    let vpn = lab.net.route(ALPHA[1], BETA[1]);
    vpn.set_mode(Mode::Down);
    let d = lab.all().await;
    sleep(secs(120)).await;
    let before = d[0].host.dials() + d[1].host.dials();
    sleep(secs(600)).await;
    let dials = d[0].host.dials() + d[1].host.dials() - before;
    println!("{dials} dials in ten minutes");
    // One every 30 s from each side.
    assert!((36..=52).contains(&dials), "{dials}");
    vpn.set_mode(Mode::Open);
    sleep(secs(31)).await;
    assert_eq!(vpn.connections(), 1);
}

/// Anything the engine relies on may have a bug. One panic must not leave a
/// device that is never looked after again.
#[tokio::test(start_paused = true)]
async fn a_panic_anywhere_is_survived() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let clock = Arc::new(Shaky {
        inner: TestClock::new(0),
        armed: AtomicBool::new(false),
    });
    let a = lab.start_with(0, 0, |c| c.clock = clock.clone()).await;
    let b = lab.start(1).await;
    meet(&[&a, &b]).await;
    let mut next = noise(seed());
    let mut hits = 0;
    for _ in 0..200 {
        sleep(ms(next() % 3000)).await;
        clock.armed.store(true, Relaxed);
        sleep(secs(3)).await;
        hits += u32::from(!clock.armed.swap(false, Relaxed));
    }
    println!("{hits} panics");
    assert!(hits > 100);
    // Only alpha's own care brings it back.
    sleep(secs(15)).await;
    b.host.set_mode(Mode::Dropping);
    a.until_lost(&b, secs(6)).await;
    b.host.set_mode(Mode::Open);
    a.until_state(&b, DeviceState::Connected, secs(12)).await;
    a.copy("still here");
    b.until_text("still here", secs(1)).await;
}

/// Panics once each time it is armed.
struct Shaky {
    inner: Arc<TestClock>,
    armed: AtomicBool,
}

impl Clock for Shaky {
    fn wall_ms(&self) -> u64 {
        self.inner.wall_ms()
    }
    fn boot_ms(&self) -> u64 {
        assert!(!self.armed.swap(false, Relaxed), "a bug");
        self.inner.boot_ms()
    }
}

/// A greeting says whether its device is paused. On a slow route it can arrive
/// after later news that came by a quick one.
#[tokio::test(start_paused = true)]
async fn a_late_greeting_does_not_bring_back_a_pause() {
    let lab = Lab::new(&["alpha", "beta"], true);
    // Only alpha can dial the VPN. Another greeting from there could hide what
    // went wrong with the first.
    let lan = addrs(
        &ALPHA[..1].iter().map(|a| a.to_string()).collect::<Vec<_>>(),
        PORT,
    );
    let (pa, pb) = (lab.path(0), lab.path(1));
    introduce(&[
        (&pa, "alpha", lan.clone()),
        (&pb, "beta", addrs(&lab.ips[1], PORT)),
    ])
    .unwrap();
    let a = lab.start_with(0, 0, |c| c.advertise = Some(lan)).await;
    let b = lab.start(1).await;
    meet(&[&a, &b]).await;
    let slow = lab.net.route(ALPHA[1], BETA[1]);
    slow.set_delay(ms(40));
    for i in 0..30 {
        for paused in [true, false] {
            b.send(Command::SetPaused { paused });
            sleep(secs(1)).await;
            slow.cut();
            sleep(ms(i * 10)).await;
            b.send(Command::SetPaused { paused: !paused });
            sleep(secs(5)).await;
            assert_eq!(a.sees(&b).paused, !paused, "changed after {} ms", i * 10);
        }
        b.send(Command::SetPaused { paused: false });
        let text = format!("copy {i}");
        sleep(ms(100)).await;
        a.copy(&text);
        b.until_text(&text, ms(200)).await;
    }
}
