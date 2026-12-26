//! Single cases that the stories or the review turned up. Each failed on the
//! engine of 25 December 2026.

use crate::*;
use clippond_clipboard::{Flags, Generation};
use clippond_core::testing::Mode;

const SECRET: Flags = Flags {
    concealed: true,
    transient: false,
    auto_generated: false,
    apple_remote: false,
};

#[test]
fn breaker_resets_without_known_input() {
    let mut s = clippond_core::clip::SyncState::new(DeviceId([1; 32]));
    s.found(Generation(0), None, true, 0, 0);
    let mut o = clippond_core::clip::SyncState::new(DeviceId([2; 32]));
    for i in 0..4u64 {
        let now = 1000 + i * 100;
        let c = o
            .local_copy(ClipData::text(format!("in {i}")), now, now, now, None)
            .unwrap();
        s.accept(c.meta.clone(), c.data.clone(), now, 0);
        s.written(c.meta.id, Generation(i), now);
        s.local_copy(
            ClipData::text(format!("out {i}")),
            now + 5,
            now + 5,
            now + 5,
            None,
        );
    }
    assert!(s.breaker_tripped());
    // A day later the user copies something, on a system that can't tell when.
    let day = 86_400_000;
    assert!(
        s.local_copy(ClipData::text("a day later"), day, day, day, None)
            .is_some(),
        "still tripped a day later"
    );
}

#[tokio::test(start_paused = true)]
async fn copying_again_after_the_other_made_a_private_copy() {
    let (_l, a, b) = pair_up().await;
    a.copy("user@example.com");
    b.until_text("user@example.com", ms(50)).await;
    sleep(secs(5)).await;
    b.clip.user_copy_with(ClipData::text("hunter2"), SECRET);
    sleep(secs(5)).await;
    a.copy("user@example.com");
    b.until_text("user@example.com", secs(5)).await;
}

#[tokio::test(start_paused = true)]
async fn copying_again_after_a_failed_write() {
    let (_l, a, b) = pair_up().await;
    b.clip.set_behaviour(clippond_clipboard::fake::Behaviour {
        write_fails: true,
        ..Default::default()
    });
    a.copy("x");
    sleep(secs(2)).await;
    println!(
        "a shows {:?}; b's last clip has size {:?}",
        a.delivery(&b),
        b.view().last.as_ref().map(|l| l.size)
    );
    b.clip.set_behaviour(Default::default());
    a.copy("x");
    b.until_text("x", secs(5)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_read_of_an_older_copy_loses_to_a_newer_one() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start_with(0, 0, |c| c.inline_clipboard = None).await;
    let b = lab.start_with(1, 0, |c| c.inline_clipboard = None).await;
    meet(&[&a, &b]).await;
    b.clip.set_behaviour(clippond_clipboard::fake::Behaviour {
        read_delay: ms(1500),
        ..Default::default()
    });
    b.copy("older, on b");
    sleep(ms(700)).await;
    a.copy("newer, on a");
    sleep(ms(2500)).await;
    println!("a has {:?}, b has {:?}", a.text(), b.text());
    assert_eq!(a.text(), "newer, on a");
}

async fn restart(lab: &Lab, i: usize, old: Dev) -> Dev {
    old.host.power_off();
    old.send(Command::Shutdown);
    sleep(ms(500)).await;
    let (mut c, mut d) = lab.config(i, 0);
    c.clipboard = Arc::new(old.clip.clone());
    d.clip = old.clip.clone();
    d.with(Engine::start(c).await.unwrap())
}

#[tokio::test(start_paused = true)]
async fn a_restart_keeps_the_users_own_copy() {
    let (lab, a, b) = pair_up().await;
    a.copy("older");
    b.until_text("older", ms(50)).await;
    sleep(secs(60)).await;
    b.clip.user_copy_with(ClipData::text("hunter2"), SECRET);
    sleep(secs(60)).await;
    let b = restart(&lab, 1, b).await;
    a.until_state(&b, DeviceState::Connected, secs(12)).await;
    sleep(secs(5)).await;
    assert_eq!(b.text(), "hunter2");
}

#[tokio::test(start_paused = true)]
async fn three_that_return_at_once_agree() {
    let mut apart = 0;
    for _ in 0..20 {
        let lab = Lab::new(&["alpha", "beta", "gamma"], false);
        let d = lab.all().await;
        for r in d.iter().flat_map(|d| d.host.routes()) {
            r.set_delay(ms(3));
            r.set_mode(Mode::Down);
        }
        sleep(secs(2)).await;
        d[0].copy("first");
        sleep(secs(5)).await;
        d[1].copy("second");
        sleep(secs(20)).await;
        for r in d.iter().flat_map(|d| d.host.routes()) {
            r.set_mode(Mode::Open);
        }
        for x in &d {
            x.send(Command::NetworkChanged);
        }
        meet(&d.iter().collect::<Vec<_>>()).await;
        sleep(secs(60)).await;
        let t: Vec<_> = d.iter().map(Dev::text).collect();
        if t.iter().any(|t| t != "second") {
            apart += 1;
            println!("{t:?}");
        }
    }
    assert_eq!(apart, 0, "of 20");
}

#[tokio::test(start_paused = true)]
async fn pausing_stops_a_transfer() {
    let (_l, a, b) = pair_up().await;
    a.host.routes()[0].set_rate(Some(50_000_000));
    a.clip.user_copy(ClipData::png(png(10 << 20, 1)));
    sleep(ms(200)).await;
    a.send(Command::SetPaused { paused: true });
    sleep(secs(10)).await;
    assert_eq!(b.arrivals(), 0, "it arrived although sharing was paused");
}

#[tokio::test(start_paused = true)]
async fn a_clip_kept_for_a_paused_device_keeps_its_age() {
    let lab = Lab::new(&["alpha", "beta", "gamma"], false);
    let d = lab.all().await;
    let (a, b, c) = (&d[0], &d[1], &d[2]);
    b.send(Command::SetPaused { paused: true });
    sleep(secs(1)).await;
    a.copy("older");
    c.until_text("older", ms(50)).await;
    sleep(secs(60)).await;
    c.host.set_mode(Mode::Down);
    sleep(secs(60)).await;
    c.copy("newer");
    sleep(secs(60)).await;
    b.send(Command::SetPaused { paused: false });
    b.until_text("older", secs(1)).await;
    // Only B can reach C.
    lab.net.route("10.0.0.2", "10.0.0.3").set_mode(Mode::Open);
    b.until_state(c, DeviceState::Connected, secs(12)).await;
    sleep(secs(5)).await;
    assert_eq!((b.text(), c.text()), ("newer".into(), "newer".into()));
}

#[tokio::test(start_paused = true)]
async fn an_old_clip_is_offered_after_a_long_pause() {
    let (_l, a, b) = pair_up().await;
    b.send(Command::SetPaused { paused: true });
    sleep(secs(1)).await;
    a.copy("missed");
    sleep(secs(400)).await;
    b.send(Command::SetPaused { paused: false });
    sleep(secs(30)).await;
    assert!(
        b.sees(&a).has_older_clip || b.text() == "missed",
        "nothing says that a clip was missed"
    );
}

#[tokio::test(start_paused = true)]
async fn a_transfer_that_was_overtaken_is_answered() {
    let lab = Lab::new(&["alpha", "beta", "gamma"], false);
    let d = lab.all().await;
    let (a, b, c) = (&d[0], &d[1], &d[2]);
    lab.net.route("10.0.0.1", "10.0.0.3").set_mode(Mode::Down);
    lab.net
        .route("10.0.0.1", "10.0.0.2")
        .set_rate(Some(50_000_000));
    sleep(secs(5)).await;
    a.clip.user_copy(ClipData::png(png(10 << 20, 1)));
    sleep(ms(300)).await;
    c.copy("from gamma");
    b.until_text("from gamma", ms(100)).await;
    sleep(secs(1)).await;
    assert!(
        matches!(a.delivery(b), Some(Delivery::Refused { .. })),
        "{:?}",
        a.delivery(b)
    );
    // Alpha can't hear from gamma, so beta passes on what overtook its image.
    a.until_text("from gamma", secs(10)).await;
}

#[tokio::test(start_paused = true)]
async fn a_restless_network_does_not_get_a_friend_banned() {
    let lab = Lab::new(&["alpha", "beta"], false);
    // A doesn't know where B is, so only B can dial.
    let nowhere = addrs(&["10.0.0.99".into()], PORT);
    let (pa, pb) = (lab.path(0), lab.path(1));
    introduce(&[
        (&pa, "alpha", addrs(&lab.ips[0], PORT)),
        (&pb, "beta", nowhere.clone()),
    ])
    .unwrap();
    let a = lab.start(0).await;
    let b = lab.start_with(1, 0, |c| c.advertise = Some(nowhere)).await;
    meet(&[&a, &b]).await;
    let r = lab.net.route("10.0.0.1", "10.0.0.2");
    r.set_delay(ms(60));
    for _ in 0..45 {
        b.send(Command::NetworkChanged);
        sleep(ms(200)).await;
    }
    r.cut();
    b.until_lost(&a, secs(1)).await;
    let took = b.until_state(&a, DeviceState::Connected, secs(90)).await;
    println!("b was back after {took:?}");
    assert!(took < secs(12));
}

#[tokio::test(start_paused = true)]
async fn copying_the_same_again_while_apart() {
    let (_l, a, b) = pair_up().await;
    a.copy("x");
    b.until_text("x", ms(50)).await;
    a.host.set_mode(Mode::Down);
    sleep(secs(2)).await;
    b.copy("y");
    sleep(secs(2)).await;
    a.copy("x");
    sleep(secs(2)).await;
    a.host.set_mode(Mode::Open);
    a.until_state(&b, DeviceState::Connected, secs(12)).await;
    sleep(secs(30)).await;
    println!(
        "a has {:?}, b has {:?}, a says {:?}",
        a.text(),
        b.text(),
        a.delivery(&b)
    );
    assert_eq!(a.text(), b.text());
}

/// Copies into a dead connection, then does `then`, and is apart for `minutes`.
async fn unanswered(minutes: u64, then: impl Fn(&Dev)) -> (Lab, Dev, Dev) {
    let (lab, a, b) = pair_up().await;
    b.copy("before");
    a.until_text("before", ms(50)).await;
    a.host.set_mode(Mode::Dropping);
    a.copy("into the void");
    sleep(secs(5)).await;
    then(&a);
    sleep(secs(minutes * 60)).await;
    a.host.set_mode(Mode::Open);
    a.until_state(&b, DeviceState::Connected, secs(15)).await;
    sleep(secs(45)).await;
    println!("after {minutes} minutes b has {:?}", b.text());
    (lab, a, b)
}

#[tokio::test(start_paused = true)]
async fn an_hour_old_clip_is_not_applied() {
    let (_l, _a, b) = unanswered(60, |a| {
        a.clip.user_copy_with(ClipData::text("hunter2"), SECRET);
    })
    .await;
    assert_eq!(b.text(), "before");
}

#[tokio::test(start_paused = true)]
async fn nothing_is_sent_while_paused() {
    let (_l, _a, b) = unanswered(1, |a| a.send(Command::SetPaused { paused: true })).await;
    assert_eq!(b.text(), "before");
}

/// One path, right clocks, one person. The network stalls for a moment.
#[tokio::test(start_paused = true)]
async fn a_copy_right_after_a_stall_is_not_lost() {
    let (mut lost, mut n) = (0, 0);
    for stall in (1600..3600).step_by(300) {
        for idle in [0, 1000, 2000] {
            let (_l, a, b) = pair_up().await;
            let r = a.host.routes().remove(0);
            r.set_delay(ms(10));
            sleep(secs(5) + ms(idle)).await;
            r.set_mode(Mode::Frozen);
            a.copy("one");
            sleep(ms(stall)).await;
            r.set_mode(Mode::Open);
            a.copy("two");
            sleep(secs(60)).await;
            n += 1;
            if b.text() != "two" {
                lost += 1;
                if lost == 1 {
                    println!(
                        "stalled {stall} ms, idle {idle}: a minute later b has {:?}, both connected: {}, a says {:?}",
                        b.text(),
                        a.sees(&b).state == DeviceState::Connected
                            && b.sees(&a).state == DeviceState::Connected,
                        a.delivery(&b)
                    );
                }
            }
        }
    }
    assert_eq!(lost, 0, "of {n}");
}

/// A clip is being checked on another thread as its sender is removed.
#[tokio::test(start_paused = true)]
async fn nothing_arrives_from_a_removed_device() {
    let mut late = 0;
    for i in 0..60u64 {
        let (_l, a, b) = pair_up().await;
        a.clip.user_copy(ClipData::png(png(8 << 20, i)));
        // Up to the moment that everything has arrived but not been checked.
        while !matches!(a.delivery(&b), Some(Delivery::Sending { sent, .. }) if sent >= 7 << 20)
            && b.arrivals() == 0
        {
            tokio::task::yield_now().await;
        }
        if b.arrivals() > 0 {
            continue;
        }
        b.send(Command::RemoveDevice {
            device: a.id,
            and_introduced: false,
        });
        let mut v = b.engine.view();
        v.wait_for(|v| v.devices.is_empty()).await.unwrap();
        let before = b.arrivals();
        sleep(secs(1)).await;
        late += b.arrivals() - before;
    }
    assert_eq!(late, 0, "of 60 arrived after the removal");
}

/// Pausing halfway leaves half a clip on the other side, which must not be
/// taken for one that is still on its way.
#[tokio::test(start_paused = true)]
async fn a_transfer_begins_again_after_a_short_pause() {
    let (_l, a, b) = pair_up().await;
    a.host.routes()[0].set_rate(Some(50_000_000));
    a.clip.user_copy(ClipData::png(png(4 << 20, 1)));
    for _ in 0..3 {
        sleep(ms(200)).await;
        a.send(Command::SetPaused { paused: true });
        sleep(ms(50)).await;
        a.send(Command::SetPaused { paused: false });
    }
    a.until_delivery(&b, Delivery::OnClipboard, secs(3)).await;
    assert_eq!(b.arrivals(), 1);
}
