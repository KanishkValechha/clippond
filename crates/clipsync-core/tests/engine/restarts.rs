//! Pauses and restarts, and what is on the clipboard after them.

use crate::*;
use clipsync_core::api::RefusedBecause;
use clipsync_core::testing::Mode;

#[tokio::test(start_paused = true)]
async fn pausing_stops_both_directions_and_resuming_catches_up() {
    let (_lab, a, b) = pair_up().await;
    b.send(Command::SetPaused { paused: true });
    a.until("beta paused", secs(1), |v| v.devices[0].paused)
        .await;
    a.copy("while beta is paused");
    let refused = Delivery::Refused {
        reason: RefusedBecause::Paused,
    };
    a.until_delivery(&b, refused, secs(1)).await;
    sleep(ms(1)).await;
    b.copy("private to beta");
    sleep(secs(5)).await;
    assert_eq!((b.arrivals(), a.arrivals()), (0, 0));

    // B's own copy came later, so it stays.
    b.send(Command::SetPaused { paused: false });
    a.until("beta back", secs(1), |v| !v.devices[0].paused)
        .await;
    sleep(secs(1)).await;
    assert_eq!((b.text(), a.arrivals()), ("private to beta".into(), 0));

    b.send(Command::SetPaused { paused: true });
    a.until("beta paused", secs(1), |v| v.devices[0].paused)
        .await;
    a.copy("missed");
    sleep(secs(5)).await;
    b.send(Command::SetPaused { paused: false });
    b.until_text("missed", secs(1)).await;
    a.until_delivery(&b, Delivery::OnClipboard, secs(1)).await;
}

#[tokio::test(start_paused = true)]
async fn pausing_survives_a_restart() {
    let (lab, a, b) = pair_up().await;
    b.send(Command::SetPaused { paused: true });
    b.send(Command::Shutdown);
    timeout(secs(2), b.engine.stopped()).await.unwrap();
    b.host.power_off();
    let b = lab.start(1).await;
    meet(&[&a, &b]).await;
    assert!(b.view().paused && a.sees(&b).paused);
}

/// A clip's age is what it is when it is sent, not when somebody first wanted
/// to send it.
#[tokio::test(start_paused = true)]
async fn a_clip_that_waited_for_a_pause_tells_its_age() {
    let (_lab, a, b) = pair_up().await;
    b.send(Command::SetPaused { paused: true });
    sleep(ms(100)).await;
    a.copy("x");
    sleep(secs(200)).await;
    b.send(Command::SetPaused { paused: false });
    b.until_text("x", secs(1)).await;
    let copied = b.view().last.as_ref().unwrap().at_ms;
    let age = b.clock.wall_ms() - copied;
    assert!((200_000..202_000).contains(&age), "{age}");
}

/// Each device is restarted with a clip from another on its clipboard. Later a
/// third returns with something older.
#[tokio::test(start_paused = true)]
async fn a_restart_does_not_let_an_older_clip_replace_one_that_arrived() {
    let lab = Lab::new(&["alpha", "beta", "gamma"], false);
    let mut d = lab.all().await;
    let c = d.pop().unwrap();
    let (b, a) = (d.pop().unwrap(), d.pop().unwrap());
    c.host.set_mode(clipsync_core::testing::Mode::Down);
    c.copy("older");
    sleep(secs(10)).await;
    a.copy("newer");
    b.until_text("newer", ms(50)).await;
    a.send(Command::Shutdown);
    b.send(Command::Shutdown);
    timeout(secs(2), b.engine.stopped()).await.unwrap();
    a.host.power_off();
    b.host.power_off();
    let (mut config, mut dev) = lab.config(1, 0);
    config.clipboard = Arc::new(b.clip.clone());
    dev.clip = b.clip.clone();
    let b = dev.with(Engine::start(config).await.unwrap());
    lab.net
        .route("10.0.0.2", "10.0.0.3")
        .set_mode(clipsync_core::testing::Mode::Open);
    b.until_state(&c, DeviceState::Connected, secs(15)).await;
    sleep(secs(10)).await;
    assert_eq!(b.text(), "newer");
}

/// Runs beta with a clipboard that says what is on it only when told to.
async fn slowly(lab: &Lab, clip: &FakeClipboard) -> Dev {
    clip.be_slow();
    let clip2 = clip.clone();
    let mut b = lab
        .start_with(1, 0, |c| c.clipboard = Arc::new(clip2))
        .await;
    b.clip = clip.clone();
    b
}

/// Seen in the release app. The real clipboard takes a while to look, and the
/// others connect sooner.
#[tokio::test(start_paused = true)]
async fn a_copy_made_while_the_app_was_off_is_kept() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start(0).await;
    a.copy("older, on alpha");
    sleep(ms(450)).await;
    let clip = FakeClipboard::new();
    clip.user_copy(ClipData::text("newer, on beta"));
    let b = slowly(&lab, &clip).await;
    a.until_state(&b, DeviceState::Connected, secs(2)).await;
    sleep(secs(2)).await;
    assert_eq!(a.delivery(&b), Some(Delivery::Waiting));
    assert!(!a.sees(&b).paused);
    clip.report();
    sleep(secs(20)).await;
    assert_eq!((&*b.text(), b.arrivals()), ("newer, on beta", 0));
    let newer = Delivery::Refused {
        reason: RefusedBecause::Newer,
    };
    assert_eq!(a.delivery(&b), Some(newer));
}

/// Then what the others have is as welcome as ever.
#[tokio::test(start_paused = true)]
async fn nothing_or_an_old_clip_found_at_the_start_gives_way() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start(0).await;
    let clip = FakeClipboard::new();
    for text in ["one", "two"] {
        a.copy(text);
        let b = slowly(&lab, &clip).await;
        a.until_state(&b, DeviceState::Connected, secs(12)).await;
        sleep(secs(1)).await;
        assert_ne!(b.text(), text);
        clip.report();
        b.until_text(text, ms(50)).await;
        a.until_delivery(&b, Delivery::OnClipboard, ms(50)).await;
        b.send(Command::Shutdown);
        b.engine.stopped().await;
    }
}

/// Devices still connect, and nobody is told that a clip is there.
#[tokio::test(start_paused = true)]
async fn a_clipboard_that_never_says_what_is_there() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start(0).await;
    let clip = FakeClipboard::new();
    let b = slowly(&lab, &clip).await;
    meet(&[&a, &b]).await;
    a.copy("x");
    sleep(secs(5)).await;
    assert_eq!(a.delivery(&b), Some(Delivery::Waiting));
    sleep(secs(10)).await;
    let failed = Delivery::Refused {
        reason: RefusedBecause::Failed,
    };
    assert_eq!(a.delivery(&b), Some(failed));
    assert_eq!(
        (b.arrivals(), a.sees(&b).state),
        (0, DeviceState::Connected)
    );
    // And if it does after all, everything is put right.
    clip.report();
    b.until_text("x", ms(50)).await;
    a.until_delivery(&b, Delivery::OnClipboard, ms(50)).await;
}

/// A password manager clears a one-time code while sharing is paused. We must
/// not give it away in the moment before we notice.
#[tokio::test(start_paused = true)]
async fn what_was_cleared_during_a_pause_is_given_to_nobody() {
    for cleared in [true, false] {
        let lab = Lab::new(&["alpha", "beta"], false);
        let clip = FakeClipboard::new();
        let b = slowly(&lab, &clip).await;
        clip.report();
        clip.user_copy(ClipData::text("one-time code"));
        b.send(Command::SetPaused { paused: true });
        sleep(secs(1)).await;
        let a = lab.start(0).await;
        meet(&[&a, &b]).await;
        if cleared {
            clip.user_copy(ClipData::default());
        }
        b.send(Command::SetPaused { paused: false });
        sleep(secs(3)).await;
        assert_eq!((a.arrivals(), a.sees(&b).paused), (0, false));
        clip.report();
        sleep(secs(3)).await;
        assert_eq!(a.arrivals(), usize::from(!cleared));
    }
}

/// Two clicks on the switch, faster than anything else happens. Every resume
/// waits for a look, so there has to be one.
#[tokio::test(start_paused = true)]
async fn a_pause_of_no_length_at_all() {
    let (_lab, a, b) = pair_up().await;
    a.copy("one");
    b.until_text("one", ms(50)).await;
    for paused in [true, false, true, false] {
        b.send(Command::SetPaused { paused });
    }
    sleep(secs(1)).await;
    a.copy("two");
    b.until_text("two", ms(50)).await;
    b.copy("three");
    a.until_text("three", ms(50)).await;
}

/// Only its own app can paste it, but the user would miss it all the same.
#[tokio::test(start_paused = true)]
async fn a_copy_in_a_format_we_do_not_know_is_kept() {
    for paused in [false, true] {
        let lab = Lab::new(&["alpha", "beta"], false);
        let clip = FakeClipboard::new();
        if paused {
            let b = lab.start_with(1, 0, |c| c.clipboard = Arc::new(clip.clone()));
            let b = b.await;
            b.send(Command::SetPaused { paused });
            sleep(secs(1)).await;
            clip.user_copy_unknown();
            let a = lab.start(0).await;
            a.copy("older");
            sleep(secs(1)).await;
            b.send(Command::SetPaused { paused: false });
            sleep(secs(10)).await;
        } else {
            let a = lab.start(0).await;
            a.copy("older");
            sleep(secs(1)).await;
            clip.user_copy_unknown();
            let _b = slowly(&lab, &clip).await;
            sleep(secs(1)).await;
            clip.report();
            sleep(secs(10)).await;
        }
        assert!(clip.writes().is_empty(), "paused: {paused}");
    }
}

/// Sharing was off when it started, so nobody has looked when it is switched on.
#[tokio::test(start_paused = true)]
async fn a_copy_made_before_a_paused_start_is_kept() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let clip = FakeClipboard::new();
    let b = slowly(&lab, &clip).await;
    b.send(Command::SetPaused { paused: true });
    sleep(secs(1)).await;
    b.send(Command::Shutdown);
    b.engine.stopped().await;
    let a = lab.start(0).await;
    a.copy("older");
    sleep(secs(1)).await;
    clip.user_copy(ClipData::text("newer"));
    let b = slowly(&lab, &clip).await;
    meet(&[&a, &b]).await;
    b.send(Command::SetPaused { paused: false });
    sleep(secs(1)).await;
    clip.report();
    sleep(secs(10)).await;
    assert_eq!((&*b.text(), b.arrivals()), ("newer", 0));
}

/// Stops a device and starts it again with the clipboard it had. A crash leaves
/// on the disk what was there a moment before.
async fn restart(lab: &Lab, i: usize, old: Dev, crash: bool) -> Dev {
    let path = lab.path(i).join("last-clip.json");
    let before = std::fs::read(&path).ok();
    if crash {
        old.host.power_off();
    }
    old.send(Command::Shutdown);
    timeout(secs(2), old.engine.stopped()).await.unwrap();
    old.host.power_off();
    if crash {
        match before {
            Some(b) => std::fs::write(&path, b).unwrap(),
            None => _ = std::fs::remove_file(&path),
        }
    }
    let (mut config, mut dev) = lab.config(i, 0);
    config.clipboard = Arc::new(old.clip.clone());
    dev.clip = old.clip.clone();
    dev.with(Engine::start(config).await.unwrap())
}

/// Beta fetches an old clip while alpha is away with a copy that is older than
/// that. A restart must not forget when it was fetched.
#[tokio::test(start_paused = true)]
async fn a_clip_from_the_history_outlasts_a_restart() {
    let (lab, a, b) = pair_up().await;
    a.copy("one");
    b.until_text("one", ms(50)).await;
    let (id, data) = b.clip.writes().pop().unwrap();
    a.copy("two");
    b.until_text("two", ms(50)).await;
    a.host.set_mode(Mode::Down);
    b.until_lost(&a, secs(6)).await;
    a.copy("older than the fetch");
    sleep(secs(10)).await;
    b.clip.user_fetches(id, data);
    sleep(secs(2)).await;
    let b = restart(&lab, 1, b, false).await;
    a.host.set_mode(Mode::Open);
    a.until_state(&b, DeviceState::Connected, secs(15)).await;
    sleep(secs(5)).await;
    // Beta doesn't read again what it finds at a start, so alpha keeps its own.
    assert_eq!(b.text(), "one");
}

/// An app clears the clipboard and writes a second later, which is still the
/// same change. We know of that copy, so looking again after a pause doesn't
/// make it a new one.
#[tokio::test(start_paused = true)]
async fn a_copy_that_was_filled_in_late_is_new_only_once() {
    let (_lab, a, b) = pair_up().await;
    b.clip.user_copy(ClipData::default());
    sleep(secs(1)).await;
    b.clip.fill(ClipData::text("old, on beta"));
    a.until_text("old, on beta", ms(100)).await;
    b.send(Command::SetPaused { paused: true });
    sleep(secs(1)).await;
    a.copy("newer, on alpha");
    sleep(secs(1)).await;
    b.send(Command::SetPaused { paused: false });
    b.until_text("newer, on alpha", secs(1)).await;
    a.until_delivery(&b, Delivery::OnClipboard, ms(50)).await;
}

#[tokio::test(start_paused = true)]
async fn a_crash_right_after_a_clip_arrived_forgets_nothing() {
    let image = ClipData::png(png(300 << 10, 1));
    // The image is there already and is copied again, so that only its stamp is
    // new.
    for (wait, first, newer) in [
        (1, ClipData::text("first"), ClipData::text("newer")),
        (30, ClipData::text("first"), ClipData::text("newer")),
        (70, ClipData::text("first"), ClipData::text("newer")),
        (5, image.clone(), image),
    ] {
        let lab = Lab::new(&["alpha", "beta", "gamma"], false);
        let [a, b, c]: [Dev; 3] = lab.all().await.try_into().ok().unwrap();
        // So that the first save, which nothing delays, is over.
        c.clip.user_copy(first.clone());
        a.until_clip("the first", ms(100), |c| *c == first).await;
        sleep(secs(5)).await;
        b.host.set_mode(Mode::Down);
        b.until_lost(&a, secs(6)).await;
        b.copy("older");
        sleep(secs(10)).await;
        c.clip.user_copy(newer.clone());
        a.until_clip("the newer", ms(100), |c| *c == newer).await;
        sleep(secs(wait)).await;
        c.send(Command::Shutdown);
        c.host.power_off();
        let a = restart(&lab, 0, a, true).await;
        b.host.set_mode(Mode::Open);
        a.until_state(&b, DeviceState::Connected, secs(15)).await;
        sleep(secs(5)).await;
        assert!(a.clip.contents() == newer, "after {wait} s: {:?}", a.text());
    }
}

/// Beta learned the time from a device whose clock is an hour ahead and which has
/// gone. It starts again with a clip that has such a stamp. Alpha never met the
/// other one.
#[tokio::test(start_paused = true)]
async fn a_restart_does_not_turn_the_shared_clock_back() {
    let lab = Lab::new(&["alpha", "beta", "fast"], false);
    let b = lab.start(1).await;
    let fast = lab.start_with(2, 3_600_000, |_| {}).await;
    let a = lab.start(0).await;
    a.host.set_mode(Mode::Down);
    meet(&[&b, &fast]).await;
    fast.copy("old");
    b.until_text("old", ms(50)).await;
    fast.send(Command::Shutdown);
    fast.host.power_off();
    sleep(secs(30)).await;
    a.copy("half a minute later");
    sleep(secs(30)).await;
    let b = restart(&lab, 1, b, false).await;
    a.host.set_mode(Mode::Open);
    meet(&[&a, &b]).await;
    b.until_text("half a minute later", secs(1)).await;
}
