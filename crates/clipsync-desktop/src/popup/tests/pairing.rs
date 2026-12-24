//! Pairing by code and by link, from either side.

use super::*;

#[gpui::test]
fn pairing_is_offered_only_while_it_can_be_seen(cx: &mut TestAppContext) {
    let mut b = bench(cx, first_run());
    assert_eq!(b.engine.holds.get(), 1);
    assert_eq!(b.asked(), [Command::Probe]);
    b.popup.update(b.cx, |p, _| assert!(p.waits_for_offer()));
    b.view(offering());
    b.popup.update(b.cx, |p, _| assert!(!p.waits_for_offer()));
    b.show(false);
    assert_eq!(b.engine.holds.get(), 0);
    b.show(true);
    assert_eq!(b.engine.holds.get(), 1);
    b.keys("cmd-,");
    assert_eq!(
        (b.engine.holds.get(), b.says("title")),
        (0, "Settings".into())
    );
    // Paired from the other side, which leaves nothing to offer.
    b.go(Page::Home);
    assert_eq!(b.engine.holds.get(), 1);
    b.view(connected());
    assert_eq!(b.engine.holds.get(), 0);
    b.tab_to("done");
    b.keys("enter");
    assert!(b.node("devices").is_some() && b.node("qr").is_none());
}

#[gpui::test]
fn opens_where_most_people_want_to_be(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    for page in [Page::Pair, Page::Settings] {
        b.go(page);
        b.show(false);
        assert_eq!(b.engine.holds.get(), 0);
        b.show(true);
        assert_eq!(
            (b.engine.holds.get(), b.says("title")),
            (0, "Clip Sync".into())
        );
    }
    // Whoever looks up the code finds the rest as it was, and types on.
    b.go(Page::Join(None));
    b.cx.simulate_input("192.168.1.9");
    b.show(false);
    b.show(true);
    b.cx.simulate_input(":1");
    assert_eq!(b.says("link"), "192.168.1.9:1");
    // Even if something else had the focus.
    b.keys("shift-tab");
    b.show(false);
    b.show(true);
    assert_eq!(b.focused(), "link");
}

#[gpui::test]
fn pairs_by_link(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    b.tab_to("enter");
    b.keys("enter");
    b.asked();
    b.keys("enter");
    assert_eq!(b.says("wrong"), "Enter a link or an address first.");
    b.clipboard.user_copy(ClipData::text(format!("{LINK}\n")));
    b.keys("cmd-v");
    // A link has everything in it.
    assert!(b.node("wrong").is_none() && b.node("code").is_none());
    b.keys("enter");
    assert_eq!(b.asked(), [Command::PairWithLink { link: LINK.into() }]);

    b.view(View {
        attempt: Some(PairingAttempt::Connecting),
        ..first_run()
    });
    assert_eq!(b.says("connecting"), "Connecting…");
    assert_eq!(b.focused(), "link");
    b.view(View {
        attempt: Some(PairingAttempt::Failed {
            why: PairingError::Expired,
        }),
        ..first_run()
    });
    assert!(b.says("wrong").contains("expired"));

    let device = DeviceId([2; 32]);
    let attempt = Some(PairingAttempt::Paired {
        device,
        name: "Phone".into(),
    });
    b.view(View {
        attempt,
        ..connected()
    });
    assert_eq!(b.asked(), [Command::CancelPairing]);
    assert_eq!(b.says("title"), "Paired with Phone");
    b.go(Page::Home);
    assert_eq!(b.says("summary"), "Connected to Phone");
}

#[gpui::test]
fn pairs_by_code(cx: &mut TestAppContext) {
    let mut b = bench(
        cx,
        View {
            nearby: vec![near(1, "Workshop", "Linux")],
            ..offering()
        },
    );
    b.tab_to("nearby-1");
    b.keys("enter");
    assert_eq!(b.focused(), "code");
    assert!(b.node("link").is_none());
    b.asked();
    b.cx.simulate_input("12 34");
    b.keys("enter");
    assert!(b.says("wrong").contains("six digits"));
    assert!(b.asked().is_empty());
    b.cx.simulate_input("5-6");
    assert!(b.node("wrong").is_none());
    b.keys("tab enter");
    let code = "123456".to_string();
    assert_eq!(
        b.asked(),
        [Command::PairWithCode {
            target: "1".into(),
            code: code.clone()
        }]
    );
    // The same with an address typed by hand.
    b.go(Page::Join(None));
    b.cx.simulate_input("192.168.1.9:48653");
    b.keys("enter");
    let target = "192.168.1.9:48653".to_string();
    assert_eq!(b.asked(), [Command::PairWithCode { target, code }]);
}

#[gpui::test]
fn the_link_can_be_sent_by_hand(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    let seen = Arc::<Mutex<Vec<bool>>>::default();
    let sink = seen.clone();
    b.clipboard.subscribe(Box::new(move |e| {
        if let Event::Changed(s) = e {
            sink.lock().unwrap().push(s.flags.concealed);
        }
    }));
    b.asked();
    b.tab_to("copy");
    b.keys("enter");
    // A fresh one, since this one may be about to expire.
    assert_eq!(b.asked(), [Command::StartPairing]);
    assert!(seen.lock().unwrap().is_empty());
    let fresh = LINK.replace("AAEC", "BBBB");
    let mut view = offering();
    view.pairing.as_mut().unwrap().link = fresh.clone();
    b.view(view.clone());
    assert_eq!(b.clipboard.contents().as_text(), Some(&*fresh));
    // The mark that keeps it from other devices.
    assert_eq!(*seen.lock().unwrap(), [true]);
    let said = b.node("copied").unwrap();
    assert!(
        said.live && said.value.starts_with("Link copied."),
        "{said:?}"
    );
    // Whoever sends it leaves the popup, and it has to be good until it expires.
    b.show(false);
    assert_eq!(b.engine.holds.get(), 1);
    b.now.set(NOW + 119_000);
    b.cx.executor().advance_clock(Duration::from_secs(119));
    b.cx.run_until_parked();
    assert_eq!(b.engine.holds.get(), 1);
    b.now.set(NOW + 121_000);
    b.cx.executor().advance_clock(Duration::from_secs(5));
    b.cx.run_until_parked();
    assert_eq!(b.engine.holds.get(), 0);

    // Once a device came, nothing more is offered.
    b.show(true);
    b.tab_to("copy");
    b.keys("enter");
    b.view(offering());
    b.show(false);
    assert_eq!(b.engine.holds.get(), 1);
    b.view(connected());
    assert_eq!(b.engine.holds.get(), 0);
}

#[gpui::test]
fn pairing_that_ends_with_the_popup_closed_is_not_lost(cx: &mut TestAppContext) {
    let alone = || View {
        devices: vec![device(2, "Phone", "Android", DeviceState::Connected)],
        ..first_run()
    };
    // Showing the code, entering one, and doing neither.
    for page in [None, Some(Page::Join(None)), Some(Page::Settings)] {
        let mut b = bench(cx, offering());
        if let Some(page) = page {
            let joins = matches!(page, Page::Join(_));
            b.go(page);
            if joins {
                b.cx.simulate_input("192.168.1.9");
            }
        }
        b.show(false);
        b.view(alone());
        b.show(true);
        assert_eq!(b.says("title"), "Paired with Phone");
        assert_eq!(b.says("first-clip"), "Copy something on either device.");
    }
    // But it interrupts nobody who is doing something else.
    let mut b = bench(cx, connected());
    b.keys("cmd-,");
    let mut more = connected();
    more.devices
        .push(device(9, "Tablet", "Android", DeviceState::Connected));
    b.view(more);
    assert_eq!(b.says("title"), "Settings");
}

#[gpui::test]
fn an_empty_form_is_not_kept(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    for page in [
        Page::Join(None),
        Page::Join(Some(near(1, "Workshop", "Linux"))),
    ] {
        b.go(page);
        b.show(false);
        b.show(true);
        assert_eq!(b.says("title"), "Clip Sync");
    }
}

/// The popup closes right after the click, before there is a new link.
#[gpui::test]
fn a_copied_link_outlives_the_popup(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    b.tab_to("copy");
    b.keys("enter");
    b.show(false);
    assert_eq!(b.engine.holds.get(), 1);
    let fresh = LINK.replace("AAEC", "BBBB");
    let mut view = offering();
    view.pairing.as_mut().unwrap().link = fresh.clone();
    b.view(view);
    assert_eq!(b.clipboard.contents().as_text(), Some(&*fresh));
    b.cx.executor().advance_clock(Duration::from_secs(60));
    assert_eq!(b.engine.holds.get(), 1);
    // The Mac slept for a while. Its clock went on, and the timers didn't.
    b.now.set(NOW + 3_600_000);
    b.cx.executor().advance_clock(Duration::from_secs(5));
    b.cx.run_until_parked();
    assert_eq!(b.engine.holds.get(), 0);
}
