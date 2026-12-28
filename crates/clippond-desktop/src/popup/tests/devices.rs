//! The devices, removing one, and "Get last clip".

use super::*;

#[gpui::test]
fn time_goes_on_while_it_is_open(cx: &mut TestAppContext) {
    let mut view = connected();
    view.devices[1].last_contact_ms = Some(NOW - 5000);
    let row = DeviceId([3; 32]).to_text();
    let mut b = bench(cx, view);
    assert!(b.says(&row).ends_with("Last answered just now"));
    b.now.set(NOW + 65_000);
    b.cx.executor().advance_clock(Duration::from_secs(21));
    assert!(b.says(&row).ends_with("Last answered 1 minute ago"));
}

#[gpui::test]
fn removing_asks_first(cx: &mut TestAppContext) {
    let removes = |all: Vec<Command>| {
        let removes = |c: &Command| matches!(c, Command::RemoveDevice { .. });
        all.into_iter().filter(removes).collect::<Vec<_>>()
    };
    let mut b = bench(cx, connected());
    let phone = DeviceId([2; 32]);
    let ask = |b: &mut Bench| {
        b.tab_to(&phone.to_text());
        b.keys("enter");
        b.tab_to(&format!("{}-remove", phone.to_text()));
        b.keys("enter");
        assert_eq!(b.says("title"), "Remove Phone?");
        assert_eq!(removes(b.asked()), []);
    };
    ask(&mut b);
    // Return right after it does nothing.
    b.keys("enter");
    assert_eq!(removes(b.asked()), []);
    b.tab_to_new("cancel");
    b.keys("enter");
    assert_eq!(
        (removes(b.asked()), b.says("title")),
        (vec![], "Clippond".into())
    );

    ask(&mut b);
    let more = b.node("introduced").unwrap();
    assert_eq!(
        (more.label.as_str(), more.on),
        ("Also remove MacBook Air", Some(false))
    );
    assert!(b.says("comes-back").contains("can bring it back"));
    b.tab_to_new("remove-now");
    b.keys("enter");
    let command = |and_introduced| Command::RemoveDevice {
        device: phone,
        and_introduced,
    };
    assert_eq!(removes(b.asked()), [command(false)]);
    ask(&mut b);
    b.tab_to("introduced");
    b.keys("space");
    assert_eq!(b.node("introduced").unwrap().on, Some(true));
    assert!(b.node("comes-back").is_none());
    b.tab_to_new("remove-now");
    b.keys("enter");
    assert_eq!(removes(b.asked()), [command(true)]);
    // The next one starts from the beginning.
    ask(&mut b);
    assert_eq!(b.node("introduced").unwrap().on, Some(false));

    // It goes while the question is there, and what the user did needs no notice.
    let mut fewer = connected();
    fewer.devices.remove(0);
    let name = "Phone".into();
    let kind = NoticeKind::DeviceRemoved {
        device: phone,
        name,
        by: None,
        by_id: None,
    };
    fewer.notices = vec![Notice {
        id: 7,
        at_ms: 0,
        kind,
        others: 0,
    }];
    fewer.notices.push(Notice {
        id: 6,
        at_ms: 0,
        kind: NoticeKind::DeviceAdded {
            device: phone,
            name: "Phone".into(),
            by: None,
            by_id: None,
        },
        others: 0,
    });
    b.view(fewer);
    assert_eq!(b.says("title"), "Clippond");
    assert!(b.node("NamedInteger(\"notice\", 7)").is_none());
    let asked = b.asked();
    for id in [6, 7] {
        assert!(asked.contains(&Command::DismissNotice { id }), "{id}");
    }
    b.keyboard_lives();
}

#[gpui::test]
fn the_last_clip_can_be_fetched(cx: &mut TestAppContext) {
    let mut view = connected();
    view.devices[0].has_older_clip = true;
    view.devices[2].has_older_clip = true;
    let mut b = bench(cx, view);
    let [phone, air] = [2, 4].map(|n| DeviceId([n; 32]));
    b.tab_to(&phone.to_text());
    b.keys("enter");
    assert!(
        b.says(&format!("{}-detail", phone.to_text()))
            .contains("Has a clip from earlier")
    );
    b.asked();
    b.tab_to(&format!("{}-get", phone.to_text()));
    b.keys("enter");
    assert_eq!(b.asked(), [Command::GetLastClip { device: phone }]);
    // Not from one that is asleep.
    b.tab_to(&phone.to_text());
    b.keys("down down enter");
    assert!(b.node(&format!("{}-remove", air.to_text())).is_some());
    assert!(b.node(&format!("{}-get", air.to_text())).is_none());
}

#[gpui::test]
fn fetching_a_clip_says_how_it_goes(cx: &mut TestAppContext) {
    let older = |change: fn(&mut View)| {
        let mut v = connected();
        v.devices[0].has_older_clip = true;
        change(&mut v);
        v
    };
    let phone = DeviceId([2; 32]).to_text();
    let (get, says) = (format!("{phone}-get"), format!("{phone}-fetch"));
    let mut b = bench(cx, older(|_| ()));
    b.tab_to(&phone);
    b.keys("enter");
    let ask = |b: &mut Bench| {
        b.view(older(|_| ()));
        b.tab_to(&get);
        b.keys("enter");
        assert_eq!(b.says(&says), "The last clip is on its way…");
        assert!(b.node(&get).is_none());
    };
    ask(&mut b);
    b.arrives(3, Direction::Incoming);
    b.arrives(2, Direction::Outgoing);
    assert_eq!(b.says(&says), "The last clip is on its way…");
    b.arrives(2, Direction::Incoming);
    assert!(b.node(&says).unwrap().live);
    assert_eq!(b.says(&says), "The last clip is here now.");
    type Change = fn(&mut View);
    let failures: [(Change, &str); 3] = [
        (
            |v| v.paused = true,
            "It can't come while syncing is paused.",
        ),
        (|v| v.devices[0].paused = true, "That device is paused."),
        (
            |v| v.devices[0].state = DeviceState::Reconnecting,
            "The connection was lost. Try again later.",
        ),
    ];
    for (change, words) in failures {
        ask(&mut b);
        b.view(older(change));
        assert_eq!(b.says(&says), words);
        assert!(b.node(&get).is_none(), "not offered while it can't work");
    }
    ask(&mut b);
    b.cx.executor().advance_clock(Duration::from_secs(31));
    assert_eq!(b.says(&says), "It didn't come. Try again.");
    assert!(b.node(&get).is_some());
    // Both have the same already, so nothing is sent.
    ask(&mut b);
    let mut same = connected();
    same.last.as_mut().unwrap().id = ClipId([8; 16]);
    b.view(same);
    assert!(
        b.says(&says)
            .starts_with(concat!("This ", computer!(), " has it already"))
    );

    // The content is complete, and the clipboard is still to take it.
    ask(&mut b);
    b.lands(2);
    b.view(older(|v| v.devices[0].has_older_clip = false));
    assert_eq!(b.says(&says), "The last clip is on its way…");
    b.cx.executor().advance_clock(Duration::from_millis(4100));
    assert!(b.says(&says).contains("the clipboard here didn't take it"));
    // The engine tries again, and this time it works.
    b.arrives(2, Direction::Incoming);
    assert_eq!(b.says(&says), "The last clip is here now.");
    // The user copied something at that moment. Nothing has failed then.
    ask(&mut b);
    b.lands(2);
    b.now.set(NOW + 1000);
    let mut newer = older(|_| ());
    newer.last.as_mut().unwrap().at_ms = NOW + 1000;
    b.view(newer);
    b.cx.executor().advance_clock(Duration::from_millis(4100));
    assert_eq!(b.says(&says), "Something newer was copied here.");
}
