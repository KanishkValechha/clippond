//! Links that a browser or another app opened.

use super::*;

fn pairs(all: Vec<Command>) -> Vec<Command> {
    let pairs = |c: &Command| {
        matches!(
            c,
            Command::PairWithLink { .. } | Command::PairWithCode { .. }
        )
    };
    all.into_iter().filter(pairs).collect()
}

/// Another link than `LINK`, to somewhere else.
fn other_link(n: u8) -> String {
    LINK.replace("192.168.1.24", &format!("192.168.1.{n}"))
}

#[gpui::test]
fn a_link_from_outside_only_asks(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    b.asked();
    assert!(b.opens(LINK));
    assert_eq!(b.says("title"), "Pair with this device?");
    // Not on the button that Return would press.
    assert_eq!(b.focused(), "popup");
    // Neither what somebody was typing at that moment, nor time, nor reopening.
    b.keys("enter space");
    b.cx.executor().advance_clock(Duration::from_secs(60));
    b.show(false);
    b.show(true);
    b.view(connected());
    assert_eq!(pairs(b.asked()), []);
    assert_eq!(b.says("title"), "Pair with this device?");
    b.tab_to_new("cancel");
    b.keys("enter");
    assert_eq!(
        (pairs(b.asked()), b.says("title")),
        (vec![], "Clippond".into())
    );
    b.opens(LINK);
    b.read_it();
    b.tab_to_new("pair-link");
    b.keys("enter");
    assert_eq!(
        pairs(b.asked()),
        [Command::PairWithLink { link: LINK.into() }]
    );
    b.view(View {
        attempt: Some(PairingAttempt::Failed {
            why: PairingError::Expired,
        }),
        ..connected()
    });
    assert!(b.says("wrong").contains("expired"));
}

#[gpui::test]
fn links_that_lead_nowhere(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    b.asked();
    // Without a trace.
    for bad in [
        "clippond://pair?v=1&k=x",
        "clippond:",
        "clippond://other",
        "",
    ] {
        assert!(!b.opens(bad), "{bad}");
        assert_eq!((b.says("title"), b.asked()), ("Clippond".into(), vec![]));
    }
    let key = LINK
        .parse::<clippond_core::pairing::PairLink>()
        .unwrap()
        .key;
    b.view(View {
        me: key,
        ..connected()
    });
    b.opens(LINK);
    assert_eq!(
        b.says("asked"),
        concat!("That link belongs to this ", computer!(), ".")
    );
    b.tab_to("done");
    b.keys("enter");
    let mut known = connected();
    known.devices[1].id = key;
    b.view(known);
    b.go(Page::Home);
    b.opens(LINK);
    assert_eq!(
        b.says("asked"),
        concat!("This ", computer!(), " and Workshop are paired already.")
    );
    b.read_it();
    b.keys("tab enter");
    assert_eq!(pairs(b.asked()), []);
}

/// A press counts only if it began on the button, and the page could be read.
#[gpui::test]
fn no_stray_click_pairs(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    // The middle of the button.
    let find = |b: &mut Bench, name: &str| {
        b.tab_to_new(name);
        b.nodes();
        let place = b.focused_bounds();
        place.unwrap().center()
    };
    let (button, modifiers) = (MouseButton::Left, Modifiers::default());
    let down = |b: &mut Bench, position| {
        b.cx.simulate_event(MouseDownEvent {
            button,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        });
    };
    let up = |b: &mut Bench, position| {
        b.cx.simulate_event(MouseUpEvent {
            button,
            position,
            modifiers,
            click_count: 1,
        });
    };
    b.opens(LINK);
    b.opens(&other_link(77));
    // A double click on "Cancel" of the first, or on "Pair", meets the second.
    let place = find(&mut b, "pair-link");
    b.read_it();
    down(&mut b, place);
    b.go(Page::Home);
    assert_eq!(b.says("title"), "Pair with this device?");
    assert!(
        b.says("NamedInteger(\"address\", 1)")
            .contains("192.168.1.77")
    );
    b.read_it();
    assert_eq!(find(&mut b, "pair-link"), place);
    up(&mut b, place);
    assert_eq!(pairs(b.asked()), []);

    // Begun on "Remove", which is in the same place.
    b.go(Page::Remove(DeviceId([2; 32])));
    assert_eq!(find(&mut b, "remove-now"), place);
    down(&mut b, place);
    b.go(Page::Home);
    b.opens(LINK);
    b.read_it();
    up(&mut b, place);
    assert_eq!(pairs(b.asked()), []);

    // Too early, and it says so.
    b.go(Page::Home);
    b.opens(LINK);
    let name = |b: &mut Bench| {
        let all = b.nodes();
        let pair = all.iter().find(|n| n.id.contains("pair-link"));
        pair.unwrap().label.clone()
    };
    assert_eq!(name(&mut b), "Pair, in a moment");
    down(&mut b, place);
    up(&mut b, place);
    b.tab_to_new("pair-link");
    b.keys("enter");
    assert_eq!(pairs(b.asked()), []);
    b.read_it();
    assert_eq!(name(&mut b), "Pair");
    // Reopened, it has to be read again.
    b.show(false);
    b.show(true);
    assert_eq!(name(&mut b), "Pair, in a moment");
    b.read_it();
    down(&mut b, place);
    up(&mut b, place);
    assert_eq!(pairs(b.asked()).len(), 1);
}

#[gpui::test]
fn a_link_interrupts_nothing(cx: &mut TestAppContext) {
    let asks = |b: &mut Bench, n: u8| {
        assert_eq!(b.says("title"), "Pair with this device?");
        let all: Vec<_> = b.nodes().into_iter().map(|n| n.label).collect();
        let ip = format!("192.168.1.{n}:48653");
        assert!(all.iter().any(|l| l.starts_with(&ip)), "{ip} in {all:?}");
    };
    let cancel = |b: &mut Bench| {
        b.tab_to_new("cancel");
        b.keys("enter");
    };
    // Another question. The newest of those that come later is next.
    let mut b = bench(cx, connected());
    b.opens(LINK);
    b.opens(&other_link(2));
    b.opens(&other_link(3));
    asks(&mut b, 24);
    cancel(&mut b);
    asks(&mut b, 3);
    cancel(&mut b);
    assert_eq!(b.says("title"), "Clippond");

    // Removing something.
    b.go(Page::Remove(DeviceId([2; 32])));
    b.opens(LINK);
    assert_eq!(b.says("title"), "Remove Phone?");
    cancel(&mut b);
    asks(&mut b, 24);
    cancel(&mut b);

    // A name that is being typed.
    b.keys("cmd-,");
    b.tab_to("name");
    b.cx.simulate_input("x");
    b.asked();
    b.opens(LINK);
    assert_eq!((b.says("name"), b.asked()), ("Studiox".into(), vec![]));
    b.go(Page::Home);
    asks(&mut b, 24);
    cancel(&mut b);

    // Something typed for pairing, and pairing itself.
    b.go(Page::Join(None));
    b.cx.simulate_input("192.168.1.9");
    b.opens(LINK);
    b.show(false);
    b.opens(&other_link(4));
    b.show(true);
    assert_eq!(b.says("link"), "192.168.1.9");
    b.view(View {
        attempt: Some(PairingAttempt::Connecting),
        ..connected()
    });
    b.asked();
    b.opens(&other_link(5));
    b.show(false);
    b.show(true);
    assert_eq!(b.says("connecting"), "Connecting…");
    assert!(!b.asked().contains(&Command::CancelPairing));

    // The code that somebody is typing in elsewhere.
    let mut b = bench(cx, offering());
    b.opens(LINK);
    assert_eq!(
        (b.says("title"), b.engine.holds.get()),
        ("Pair a device".into(), 1)
    );
    // It pairs, and then it is the link's turn.
    b.view(connected());
    assert_eq!(b.says("title"), "Paired with Phone");
    b.tab_to("done");
    b.keys("enter");
    asks(&mut b, 24);
}

#[gpui::test]
fn time_to_read_begins_when_there_is_something_to_read(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    b.opens(LINK);
    b.cx.executor().advance_clock(Duration::from_secs(60));
    // The engine is up only now. Until then the popup said that it is starting.
    let (engine, by_hand) = (b.engine.clone(), b.clipboard.clone());
    let system = b.system.clone();
    b.popup.update(b.cx, |p, cx| {
        let view = Arc::new(connected());
        p.started(Rc::new(engine), Arc::new(by_hand), system, view, cx);
    });
    b.cx.run_until_parked();
    b.asked();
    b.tab_to_new("pair-link");
    b.keys("enter");
    assert_eq!(pairs(b.asked()), []);
}

#[gpui::test]
fn a_link_names_all_it_leads_to(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let far = LINK.replace(
        "a=192.168.1.24:48653,vpn:100.64.1.2:48653",
        "a=192.168.1.24:1,10.0.0.7:2,vpn:100.64.1.2:3,8.8.4.4:4,[2001:db8::1]:5,vpn:9.9.9.9:6,[fd00::1]:7",
    );
    assert!(b.opens(&far));
    let all = b.nodes();
    let all = all.iter().filter(|n| n.id.contains("address"));
    let all: Vec<_> = all.map(|n| n.value.as_str()).collect();
    assert_eq!(
        all,
        [
            "8.8.4.4:4, on the internet",
            "[2001:db8::1]:5, on the internet",
            // Whatever the link calls it.
            "9.9.9.9:6, on the internet",
            "100.64.1.2:3, VPN",
            "192.168.1.24:1",
            "10.0.0.7:2",
            "[fd00::1]:7",
        ]
    );
}

/// What a link would cover is the answer to something the user has asked for.
#[gpui::test]
fn a_link_waits_for_a_clip_that_is_being_fetched(cx: &mut TestAppContext) {
    let mut view = connected();
    view.devices[0].has_older_clip = true;
    let mut b = bench(cx, view);
    let phone = DeviceId([2; 32]).to_text();
    let says = format!("{phone}-fetch");
    b.tab_to(&phone);
    b.keys("enter");
    b.tab_to(&format!("{phone}-get"));
    b.keys("enter");
    b.opens(LINK);
    assert_eq!(b.says(&says), "The last clip is on its way…");
    // Not lost by closing the popup either, whenever the link comes.
    b.show(false);
    b.opens(&other_link(3));
    b.arrives(2, Direction::Incoming);
    b.show(true);
    assert_eq!(b.says(&says), "The last clip is here now.");
    b.opens(&other_link(4));
    assert_eq!(b.says(&says), "The last clip is here now.");
    // Now it has been seen.
    b.show(false);
    b.show(true);
    assert_eq!(b.says("title"), "Pair with this device?");
    assert!(
        b.says("NamedInteger(\"address\", 1)")
            .contains("192.168.1.4")
    );
}
