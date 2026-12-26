//! What a copy holds, and what must never leave the device.

use crate::*;
use clippond_clipboard::{Flags, Format};
use clippond_core::api::NotSent;
use clippond_core::testing::Mode;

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
