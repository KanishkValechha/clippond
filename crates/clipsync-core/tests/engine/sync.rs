//! Copying, ordering, loops and what must never leave the device.

use crate::*;
use clipsync_clipboard::{Flags, Format, fake::Behaviour};
use clipsync_core::api::{NotSent, RefusedBecause};
use clipsync_core::testing::Mode;
use std::collections::{HashMap, HashSet};

#[tokio::test(start_paused = true)]
async fn text_goes_both_ways_and_is_confirmed() {
    let (_lab, a, b) = pair_up().await;
    let mut events = a.engine.events();
    a.copy("one");
    b.until_text("one", ms(50)).await;
    a.until_delivery(&b, Delivery::OnClipboard, ms(50)).await;
    until_stage(&mut events, Stage::Confirmed).await;
    b.copy("two");
    a.until_text("two", ms(50)).await;
    let last = a.view().last.clone().unwrap();
    assert_eq!((last.from, last.size), (Some(b.id), 3));
    assert_eq!((a.arrivals(), b.arrivals()), (1, 1));
}

#[tokio::test(start_paused = true)]
async fn formatting_travels_and_a_cell_does_not_become_a_picture() {
    let (_lab, a, b) = pair_up().await;
    let cell = ClipData::text("42")
        .with(Format::Html, "<td>42</td>")
        .with(Format::Png, png(900, 1));
    a.clip.user_copy(cell);
    b.until_text("42", ms(50)).await;
    let got = b.clip.contents();
    assert_eq!(&got.get(Format::Html).unwrap()[..], b"<td>42</td>");
    assert!(got.get(Format::Png).is_none());
}

/// Every selection of these in every order.
fn orders(all: &[Format]) -> Vec<Vec<Format>> {
    let mut out = vec![Vec::new()];
    for f in all {
        let rest: Vec<_> = all.iter().copied().filter(|g| g != f).collect();
        out.extend(orders(&rest).into_iter().map(|mut o| {
            o.insert(0, *f);
            o
        }));
    }
    out.sort();
    out.dedup();
    out
}

#[tokio::test(start_paused = true)]
async fn what_counts_never_depends_on_the_order() {
    use Format::*;
    let (_lab, a, b) = pair_up().await;
    let mut n = 0;
    let all = orders(&[Text, Html, Rtf, Png, Url]);
    assert_eq!(all.len(), 326);
    for listed in all.into_iter().filter(|l| !l.is_empty()) {
        for text_is_address in [false, true] {
            let has = |f| listed.contains(&f);
            if text_is_address && !has(Text) {
                continue;
            }
            n += 1;
            let part = |f: Format| match f {
                Png => png(900, n),
                Url => format!("https://a.b/{n}").into(),
                Text if text_is_address => format!("https://a.b/{n}").into(),
                f => format!("{f:?} {n}").into(),
            };
            let with = |d: ClipData, f: Format| d.with(f, part(f));
            a.clip
                .user_copy(listed.iter().copied().fold(ClipData::default(), with));
            sleep(ms(200)).await;

            // A cell can hold an address too, but no app lists that separately.
            let from_a_web_page = has(Url) && (text_is_address || !has(Text));
            let image = has(Png) && (!has(Text) || from_a_web_page);
            let mut want = Vec::new();
            if has(Text) {
                want.push((Text, part(Text)));
            } else if has(Url) {
                want.push((Text, part(Url)));
            }
            want.extend(has(Html).then(|| (Html, part(Html))));
            want.extend((has(Rtf) && !image).then(|| (Rtf, part(Rtf))));
            want.extend(image.then(|| (Png, part(Png))));
            assert!(
                b.clip.contents().parts == want,
                "{listed:?}, {text_is_address}"
            );
        }
    }
    assert_eq!(b.arrivals() as u64, n);
}

/// An app may list text that turns out to be empty.
#[tokio::test(start_paused = true)]
async fn empty_text_counts_for_nothing() {
    let (_lab, a, b) = pair_up().await;
    let image = ClipData::png(png(900, 1));
    a.clip.user_copy(image.clone().with(Format::Text, ""));
    sleep(ms(200)).await;
    assert_eq!(b.clip.contents(), image);
    a.clip
        .user_copy(ClipData::text("").with(Format::Url, "https://a.b/"));
    b.until_text("https://a.b/", ms(200)).await;
}

#[tokio::test(start_paused = true)]
async fn blank_text_does_not_beat_a_picture() {
    let (_lab, a, b) = pair_up().await;
    for (n, blank) in [" ", "\n\u{fffc}\n", "\u{a0}\t"].into_iter().enumerate() {
        let image = ClipData::png(png(900, n as u64));
        a.clip
            .user_copy(ClipData::text(blank).with(Format::Png, png(900, n as u64)));
        sleep(ms(200)).await;
        assert_eq!(b.clip.contents(), image, "{blank:?}");
        a.clip
            .user_copy(ClipData::text(blank).with(Format::Url, "https://a.b/"));
        b.until_text("https://a.b/", ms(200)).await;
        a.copy("in between");
        b.until_text("in between", ms(200)).await;
    }

    // If the picture is no good, there is nothing left worth sending.
    let before = b.arrivals();
    for text in [" ", "\u{fffc}"] {
        a.clip
            .user_copy(ClipData::text(text).with(Format::Png, "no picture"));
        sleep(ms(200)).await;
    }
    a.copy("\u{fffc}");
    sleep(ms(200)).await;
    assert_eq!(b.arrivals(), before);

    // Spaces by themselves were meant.
    a.copy("  ");
    b.until_text("  ", ms(200)).await;
    let bold = ClipData::text(" ").with(Format::Html, "<b> </b>");
    a.clip.user_copy(bold.clone());
    sleep(ms(200)).await;
    assert_eq!(b.clip.contents(), bold);
}

/// It used to take the text down with it.
#[tokio::test(start_paused = true)]
async fn enormous_formatting_does_not_cost_the_text() {
    let (_lab, a, b) = pair_up().await;
    let rtf = "x".repeat(51 << 20);
    a.clip.user_copy(
        ClipData::default()
            .with(Format::Rtf, rtf)
            .with(Format::Text, "small"),
    );
    b.until_text("small", ms(200)).await;
    assert_eq!(b.clip.contents(), ClipData::text("small"));
}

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

#[tokio::test(start_paused = true)]
async fn secrets_and_apple_clips_never_leave() {
    let (_lab, a, b) = pair_up().await;
    a.copy("before");
    b.until_text("before", ms(50)).await;
    let mut events = a.engine.events();
    for f in [
        Flags {
            concealed: true,
            ..Flags::default()
        },
        Flags {
            apple_remote: true,
            ..Flags::default()
        },
        Flags {
            transient: true,
            ..Flags::default()
        },
        Flags {
            auto_generated: true,
            ..Flags::default()
        },
    ] {
        a.clip.user_copy_with(ClipData::text("private"), f);
        sleep(secs(10)).await;
    }
    assert_eq!((b.text(), b.arrivals()), ("before".into(), 1));
    assert!(events.try_recv().is_err(), "nothing was read or sent");

    // The password is newer than anything B has, even after a reconnection.
    let concealed = Flags {
        concealed: true,
        ..Flags::default()
    };
    a.clip.user_copy_with(ClipData::text("hunter2"), concealed);
    a.host.routes()[0].cut();
    sleep(secs(5)).await;
    assert_eq!((a.text(), b.text()), ("hunter2".into(), "before".into()));
    assert!(!b.sees(&a).has_older_clip);
    // B's next copy still wins.
    b.copy("after");
    a.until_text("after", ms(50)).await;
}

#[tokio::test(start_paused = true)]
async fn files_stay_here_with_a_reason() {
    let (_lab, a, b) = pair_up().await;
    a.clip
        .user_copy(ClipData::default().with(Format::Files, "x"));
    a.until("a notice", secs(1), |v| {
        v.notices.iter().any(|n| {
            n.kind
                == NoticeKind::NotSent {
                    why: NotSent::Files,
                }
        })
    })
    .await;
    let id = a.view().notices[0].id;
    a.send(Command::DismissNotice { id });
    a.until("no notice", secs(1), |v| v.notices.is_empty())
        .await;
    assert_eq!(b.arrivals(), 0);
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

/// Password managers clear a one-time code after a while. It must be gone then,
/// also for a device that comes along later.
#[tokio::test(start_paused = true)]
async fn a_cleared_clipboard_gives_nothing_away() {
    for paused in [false, true] {
        let (_lab, a, b) = pair_up().await;
        b.host.set_mode(Mode::Down);
        a.until_lost(&b, secs(6)).await;
        a.copy("a one-time code");
        sleep(secs(1)).await;
        a.send(Command::SetPaused { paused });
        sleep(secs(1)).await;
        a.clip.user_copy(ClipData::default());
        sleep(secs(20)).await;
        a.send(Command::SetPaused { paused: false });
        b.host.set_mode(Mode::Open);
        a.until_state(&b, DeviceState::Connected, secs(15)).await;
        sleep(secs(40)).await;
        assert_eq!(
            (a.text(), b.text()),
            ("".into(), "".into()),
            "paused: {paused}"
        );

        // Clearing is no copy, so the other keeps what it has. But it doesn't
        // bring that back, and copying it again does.
        b.copy("same");
        a.until_text("same", ms(50)).await;
        a.send(Command::SetPaused { paused });
        sleep(secs(1)).await;
        a.clip.user_copy(ClipData::default());
        a.send(Command::SetPaused { paused: false });
        sleep(secs(40)).await;
        assert_eq!(
            (a.text(), b.text()),
            ("".into(), "same".into()),
            "paused: {paused}"
        );
        b.copy("same");
        a.until_text("same", ms(50)).await;
    }
    // Nor does the rest of it follow if it was on its way. This takes 2 s.
    let (_lab, a, b) = pair_up().await;
    a.host.routes()[0].set_rate(Some(20_000_000));
    a.clip.user_copy(ClipData::png(png(5 << 20, 1)));
    sleep(ms(500)).await;
    a.clip.user_copy(ClipData::default());
    a.until("nothing to give", ms(20), |v| v.last.is_none())
        .await;
    sleep(secs(40)).await;
    assert_eq!(b.arrivals(), 0);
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
