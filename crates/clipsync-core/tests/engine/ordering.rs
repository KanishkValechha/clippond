//! Which copy wins: order, clocks, time apart, and writes that fail.

use crate::*;
use clipsync_clipboard::{Flags, fake::Behaviour};
use clipsync_core::testing::Mode;
use std::collections::{HashMap, HashSet};

#[tokio::test(start_paused = true)]
async fn copying_a_then_b_then_a_again_arrives_three_times() {
    let (_lab, a, b) = pair_up().await;
    for t in ["a", "b", "a"] {
        a.copy(t);
        b.until_text(t, ms(50)).await;
    }
    a.copy("a");
    sleep(secs(1)).await;
    assert_eq!(b.arrivals(), 3);
}

/// Checks after a while that nobody got the same clip twice, that everybody
/// ends up the same, and that they then keep quiet.
async fn settle(devs: &[Dev], last: &str) {
    sleep(secs(5)).await;
    let count = |devs: &[Dev]| devs.iter().map(Dev::arrivals).collect::<Vec<_>>();
    let before = count(devs);
    sleep(secs(600)).await;
    assert_eq!(count(devs), before, "they should be silent");
    for d in devs {
        assert_eq!(d.text(), last);
        let writes = d.clip.writes();
        let ids: HashSet<_> = writes.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids.len(), writes.len(), "a clip was written twice");
    }
}

#[tokio::test(start_paused = true)]
async fn three_devices_copying_at_random_for_ten_minutes() {
    let mut next = noise(seed());
    let lab = Lab::new(&["alpha", "beta", "gamma"], true);
    let devs = lab.all().await;
    for r in devs.iter().flat_map(|d| d.host.routes()) {
        r.set_delay(ms(next() % 20));
    }
    let end = Instant::now() + secs(600);
    let mut expected = HashMap::new();
    let mut last = String::new();
    let mut n = 0;
    while Instant::now() < end {
        // A round trip is at most 40 ms, so each copy has time to spread.
        sleep(ms(100 + next() % 4000)).await;
        let by = (next() % 3) as usize;
        last = format!("copy {n}");
        n += 1;
        devs[by].copy(&last);
        *expected.entry(by).or_insert(0) += 1;
    }
    settle(&devs, &last).await;
    for (i, d) in devs.iter().enumerate() {
        assert_eq!(
            d.arrivals(),
            n - expected.get(&i).unwrap_or(&0),
            "one delivery each"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn copies_at_the_same_instant_converge() {
    let mut next = noise(seed());
    let lab = Lab::new(&["alpha", "beta", "gamma"], false);
    let devs = lab.all().await;
    for r in devs.iter().flat_map(|d| d.host.routes()) {
        r.set_delay(ms(1 + next() % 30));
    }
    for round in 0..50 {
        for d in &devs {
            d.copy(&format!("{round} from {:?}", d.id));
            sleep(ms(next() % 10)).await;
        }
        sleep(secs(1)).await;
        assert!(
            devs.iter().all(|d| d.text() == devs[0].text()),
            "round {round}"
        );
    }
    settle(&devs, &devs[0].text()).await;
}

#[tokio::test(start_paused = true)]
async fn clocks_an_hour_apart_still_agree() {
    let mut next = noise(seed());
    let lab = Lab::new(&["alpha", "beta", "gamma"], false);
    let mut devs = Vec::new();
    for (i, hours) in [-1, 0, 1].into_iter().enumerate() {
        devs.push(lab.start_with(i, hours * 3_600_000, |_| {}).await);
    }
    meet(&devs.iter().collect::<Vec<_>>()).await;
    for n in 0..100 {
        let text = format!("copy {n}");
        devs[(next() % 3) as usize].copy(&text);
        for d in &devs {
            d.until_text(&text, ms(100)).await;
        }
        sleep(ms(next() % 2000)).await;
    }
    settle(&devs, "copy 99").await;
}

/// `a` copies while apart, and they meet again after `minutes`.
async fn apart_for(minutes: u64) -> (Lab, Dev, Dev) {
    // The clocks disagree, which must make no difference.
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start_with(0, -3_600_000, |_| {}).await;
    let b = lab.start(1).await;
    meet(&[&a, &b]).await;
    b.copy("old");
    a.until_text("old", ms(50)).await;
    let route = lab.net.route("10.0.0.1", "10.0.0.2");
    route.set_mode(clipsync_core::testing::Mode::Down);
    sleep(secs(30)).await;
    a.copy("while apart");
    a.until_delivery(&b, Delivery::Waiting, secs(1)).await;
    sleep(secs(minutes * 60)).await;
    route.set_mode(clipsync_core::testing::Mode::Open);
    a.until_state(&b, DeviceState::Connected, secs(15)).await;
    b.until_state(&a, DeviceState::Connected, secs(15)).await;
    sleep(secs(1)).await;
    (lab, a, b)
}

#[tokio::test(start_paused = true)]
async fn a_clip_four_minutes_old_is_applied() {
    let (_lab, a, b) = apart_for(4).await;
    assert_eq!(
        (a.text(), b.text()),
        ("while apart".into(), "while apart".into())
    );
    a.until_delivery(&b, Delivery::OnClipboard, secs(1)).await;
    assert_eq!(b.arrivals(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_clip_six_minutes_old_waits_to_be_asked_for() {
    let (_lab, a, b) = apart_for(6).await;
    assert_eq!((a.text(), b.text()), ("while apart".into(), "old".into()));
    assert!(b.sees(&a).has_older_clip);
    assert!(!a.sees(&b).has_older_clip);
    b.send(Command::GetLastClip { device: a.id });
    b.until_text("while apart", secs(1)).await;
    b.until("the button to go", secs(1), |v| {
        !v.devices[0].has_older_clip
    })
    .await;
    assert_eq!(b.arrivals(), 1);
    // And everything still works from here.
    b.copy("next");
    a.until_text("next", ms(50)).await;
}

#[tokio::test(start_paused = true)]
async fn after_being_apart_the_later_copy_wins_on_both() {
    let lab = Lab::new(&["alpha", "beta"], false);
    // A's clock is an hour ahead, so its stamp is the larger one.
    let a = lab.start_with(0, 3_600_000, |_| {}).await;
    let b = lab.start(1).await;
    meet(&[&a, &b]).await;
    let route = lab.net.route("10.0.0.1", "10.0.0.2");
    route.set_mode(clipsync_core::testing::Mode::Down);
    sleep(secs(5)).await;
    a.copy("first");
    sleep(secs(5)).await;
    b.copy("second");
    route.set_mode(clipsync_core::testing::Mode::Open);
    a.until_text("second", secs(12)).await;
    sleep(secs(5)).await;
    assert_eq!(b.text(), "second");
    b.copy("third");
    a.until_text("third", ms(50)).await;
}

/// Copying a password tells the others nothing but the time, and that they need.
#[tokio::test(start_paused = true)]
async fn a_copy_after_a_private_one_is_later_whatever_the_clocks_say() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start(0).await;
    // An hour ahead.
    let b = lab.start_with(1, 3_600_000, |_| {}).await;
    meet(&[&a, &b]).await;
    for i in 0..5 {
        let secret = Flags {
            concealed: true,
            ..Flags::default()
        };
        for _ in 0..50 {
            b.clip.user_copy_with(ClipData::text("hunter2"), secret);
        }
        sleep(ms(50)).await;
        let text = format!("copy {i}");
        a.copy(&text);
        b.until_text(&text, ms(50)).await;
    }
}

/// On its return the line brings a greeting, and that settles it.
#[tokio::test(start_paused = true)]
async fn a_failure_that_nobody_heard_of_does_not_leave_a_clip_in_limbo() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start(0).await;
    let b = lab
        .start_with(1, 0, |c| c.inline_clipboard = Some(ms(300)))
        .await;
    meet(&[&a, &b]).await;
    b.clip.set_behaviour(Behaviour {
        write_fails: true,
        ..Behaviour::default()
    });
    a.copy("x");
    a.until_delivery(&b, Delivery::Received, ms(50)).await;
    let line = lab.net.route(ALPHA[0], BETA[0]);
    line.set_mode(Mode::Down);
    line.cut();
    sleep(secs(2)).await;
    assert_eq!(b.arrivals(), 0);
    b.clip.set_behaviour(Behaviour::default());
    line.set_mode(Mode::Open);
    b.until_text("x", secs(2)).await;
    a.until_delivery(&b, Delivery::OnClipboard, ms(50)).await;
}

/// The clipboard's helper is slow to be replaced, and then finds what the last
/// one wrote. That is no reason to call it newer than the next copy.
#[tokio::test(start_paused = true)]
async fn a_write_that_worked_after_all_replaces_nothing() {
    let (_lab, a, b) = pair_up().await;
    b.clip.set_behaviour(Behaviour {
        write_unheard: true,
        ..Behaviour::default()
    });
    a.copy("first");
    b.until_text("first", ms(50)).await;
    sleep(secs(1)).await;
    a.copy("second");
    b.clip.report();
    b.until_text("second", secs(5)).await;
    sleep(secs(10)).await;
    assert_eq!((&*a.text(), &*b.text()), ("second", "second"));
    assert_eq!(a.arrivals(), 0);
}

/// The same, with the same clip on its way for the second time.
#[tokio::test(start_paused = true)]
async fn a_write_that_worked_after_all_is_not_repeated() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start(0).await;
    let b = lab
        .start_with(1, 0, |c| c.inline_clipboard = Some(ms(300)))
        .await;
    meet(&[&a, &b]).await;
    b.clip.set_behaviour(Behaviour {
        write_unheard: true,
        ..Behaviour::default()
    });
    a.copy("x");
    b.until_text("x", ms(400)).await;
    // The next greeting brings it again.
    lab.net.route(ALPHA[0], BETA[0]).cut();
    a.until_delivery(&b, Delivery::Received, secs(1)).await;
    b.clip.report();
    a.until_delivery(&b, Delivery::OnClipboard, ms(400)).await;
    sleep(secs(10)).await;
    assert_eq!(
        (b.arrivals(), a.delivery(&b)),
        (1, Some(Delivery::OnClipboard))
    );
}

/// While a newer clip is being written, the older one is refused once and not
/// offered again at once.
#[tokio::test(start_paused = true)]
async fn an_overtaken_clip_is_not_sent_over_and_over() {
    let lab = Lab::new(&["alpha", "beta", "gamma"], false);
    let [a, c] = [lab.start(0).await, lab.start(2).await];
    let b = lab
        .start_with(1, 0, |c| c.inline_clipboard = Some(secs(40)))
        .await;
    meet(&[&a, &b, &c]).await;
    lab.net.route(ALPHA[0], GAMMA).set_mode(Mode::Dropping);
    lab.net.route(BETA[0], GAMMA).set_delay(ms(50));
    // The connection for large clips comes a little later.
    sleep(secs(5)).await;
    let mut events = c.engine.events();
    // Too large to go along with its announcement.
    c.clip.user_copy(ClipData::png(png(300 << 10, 1)));
    sleep(ms(5)).await;
    a.copy("newer");
    // Long enough for a few heartbeats, which say that nothing is there yet.
    b.until_text("newer", secs(41)).await;
    let mut sent = 0;
    while let Ok(e) = events.try_recv() {
        sent += usize::from(matches!(e, Event::Trace { stage, .. } if stage == Stage::Sent));
    }
    assert_eq!(sent, 1);
}

/// It still holds what it held before, so it takes nothing older instead.
#[tokio::test(start_paused = true)]
async fn a_failed_write_brings_back_nothing_older() {
    let lab = Lab::new(&["alpha", "beta", "gamma"], false);
    let [a, b, c] = [lab.start(0).await, lab.start(1).await, lab.start(2).await];
    meet(&[&a, &b, &c]).await;
    let lines = [ALPHA[0], BETA[0]].map(|to| lab.net.route(to, GAMMA));
    for line in &lines {
        line.set_mode(Mode::Down);
        line.cut();
    }
    c.copy("older");
    sleep(secs(1)).await;
    a.copy("one");
    b.until_text("one", ms(50)).await;
    lines[1].set_mode(Mode::Open);
    c.until_state(&b, DeviceState::Connected, secs(2)).await;
    b.clip.set_behaviour(Behaviour {
        write_fails: true,
        ..Behaviour::default()
    });
    a.copy("two");
    sleep(ms(100)).await;
    b.clip.set_behaviour(Behaviour::default());
    sleep(secs(60)).await;
    assert_eq!((&*b.text(), b.arrivals()), ("one", 1));
    assert_eq!(&*c.text(), "one");
}

/// It was made while nobody watched, and before the other one.
#[tokio::test(start_paused = true)]
async fn a_copy_noticed_late_was_not_made_late() {
    let (lab, a, b) = pair_up().await;
    b.clip.hold_reports();
    b.copy("earlier");
    let line = lab.net.route(ALPHA[0], BETA[0]);
    line.set_mode(Mode::Down);
    line.cut();
    sleep(secs(5)).await;
    a.copy("later");
    sleep(secs(1)).await;
    b.clip.says_age(secs(6));
    b.clip.report();
    line.set_mode(Mode::Open);
    b.until_text("later", secs(2)).await;
    sleep(secs(5)).await;
    assert_eq!((&*a.text(), a.arrivals()), ("later", 0));
}

/// What looks at the clipboard crashed, and the user copies before there is
/// another.
#[tokio::test(start_paused = true)]
async fn a_copy_that_nobody_has_reported_is_not_written_over() {
    let (_lab, a, b) = pair_up().await;
    a.copy("one");
    b.until_text("one", ms(50)).await;
    b.clip.hold_reports();
    b.copy("two");
    a.copy("three");
    sleep(secs(10)).await;
    assert_eq!((&*b.text(), b.arrivals()), ("two", 1));
}

/// The user picks an old clip of ours from a clipboard history, which puts it
/// back with our marker on it.
#[tokio::test(start_paused = true)]
async fn a_clip_from_the_history_is_a_copy() {
    let (_lab, a, b) = pair_up().await;
    a.copy("one");
    b.until_text("one", ms(50)).await;
    let (id, data) = b.clip.writes().pop().unwrap();
    a.copy("two");
    b.until_text("two", ms(50)).await;
    sleep(secs(10)).await;
    b.clip.write(&data, id, b.clip.generation()).unwrap();
    a.until_text("one", ms(50)).await;
    // Our own writes are reported like that too, and lead nowhere.
    sleep(secs(10)).await;
    assert_eq!((a.arrivals(), b.arrivals()), (1, 3));
}

#[tokio::test(start_paused = true)]
async fn clocks_years_apart_still_agree() {
    const YEAR: i64 = 365 * 24 * 3_600_000;
    for years in [1, 9, 10, 11, 30, 99] {
        for skew in [years * YEAR + 1000, -years * YEAR + 1000] {
            let lab = Lab::new(&["alpha", "beta"], false);
            let (a, b) = (lab.start(0).await, lab.start_with(1, skew, |_| {}).await);
            meet(&[&a, &b]).await;
            for (from, to, text) in [(&a, &b, "one"), (&b, &a, "two"), (&a, &b, "three")] {
                from.copy(text);
                to.until_text(text, ms(50)).await;
                from.until_delivery(to, Delivery::OnClipboard, ms(50)).await;
                sleep(secs(1)).await;
            }
        }
    }
}

/// The clocks differ by a third of a second. Enough to matter, and more than a
/// message takes.
#[tokio::test(start_paused = true)]
async fn clocks_a_little_apart_still_agree() {
    for skew in [300, -300] {
        let lab = Lab::new(&["alpha", "beta"], false);
        let (a, b) = (lab.start(0).await, lab.start_with(1, skew, |_| {}).await);
        a.host.set_mode(Mode::Down);
        // They never talked, so each goes by its own clock.
        let (ahead, behind) = if skew > 0 { (&b, &a) } else { (&a, &b) };
        ahead.copy("first");
        sleep(ms(150)).await;
        behind.copy("second");
        a.host.set_mode(Mode::Open);
        a.send(Command::NetworkChanged);
        ahead.until_text("second", secs(15)).await;
        sleep(secs(5)).await;
        assert_eq!(behind.text(), "second");
    }
}

/// If a clip comes from a third device, that one should get it to everybody. So
/// others wait, or each clip would be sent many times over.
#[tokio::test(start_paused = true)]
async fn a_clip_is_passed_on_only_after_a_while() {
    let lab = Lab::new(&["alpha", "beta", "gamma"], false);
    let [a, b, c]: [Dev; 3] = lab.all().await.try_into().ok().unwrap();
    sleep(secs(5)).await;
    let slow = lab.net.route("10.0.0.1", "10.0.0.3");
    let sent = |events: &mut broadcast::Receiver<Event>| {
        let to_c =
            |e| matches!(e, Event::Trace { stage: Stage::Sent, peer, .. } if peer == Some(c.id));
        std::iter::from_fn(|| events.try_recv().ok())
            .filter(|e| to_c(e.clone()))
            .count()
    };
    let mut events = b.engine.events();
    slow.set_delay(ms(300));
    a.copy("one");
    b.until_text("one", ms(50)).await;
    // Gamma tells everybody that it has nothing.
    c.send(Command::Probe);
    c.until_text("one", ms(500)).await;
    sleep(secs(30)).await;
    assert_eq!(sent(&mut events), 0);
    // The way there is broken, and nobody has noticed yet.
    slow.set_mode(Mode::Dropping);
    a.copy("two");
    let took = c.until_text("two", secs(8)).await;
    assert!(took >= secs(2), "{took:?}");
    assert_eq!(sent(&mut events), 1);
}
