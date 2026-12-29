//! What a screen reader gets.

use super::*;

#[gpui::test]
fn the_first_run_reads_in_order(cx: &mut TestAppContext) {
    let mut b = bench(
        cx,
        View {
            nearby: vec![near(1, "Workshop", "Linux")],
            ..offering()
        },
    );
    let nodes = b.nodes();
    let ids: Vec<_> = nodes.iter().map(|n| n.id.as_str()).skip(1).collect();
    assert_eq!(
        ids,
        [
            "popup",
            "title",
            "settings",
            "qr",
            "scan",
            "code-caption",
            "code-shown",
            "address",
            "copy",
            "nearby-title",
            "nearby",
            "nearby-1",
            "enter",
        ]
    );
    let find = |id: &str| nodes.iter().find(|n| n.id == id).unwrap();
    // Digit by digit, or it would be read as a large number.
    assert_eq!(find("code-shown").value, "4 8 2, 9 1 3");
    assert!(find("qr").role == "Image" && find("qr").label.contains("4 8 2, 9 1 3"));
    // The one on this network, and not the VPN's.
    assert_eq!(
        find("address").value,
        concat!("This ", computer!(), ": 192.168.1.24:48653")
    );
    for n in nodes.iter().skip(1) {
        assert!(!n.id.is_empty() && !n.label.is_empty(), "{n:?}");
        assert!(
            n.role != "Button" || n.does.contains(&"Click".into()),
            "{n:?}"
        );
    }
}

#[gpui::test]
fn a_reader_hears_the_state_of_every_device(cx: &mut TestAppContext) {
    let mut b = bench(cx, all_states());
    let said: Vec<_> = b.nodes().into_iter().map(|n| n.label).collect();
    for row in [
        "Phone, Connected. Android · this network",
        "Tablet, Connected. Android · VPN · paused there",
        "Studio display, Checking. macOS · this network",
        "Workshop, Reconnecting. Last answered 7 minutes ago",
        "MacBook Air, Asleep. Last answered 7 minutes ago",
        "Server, Not reachable. Last answered 7 minutes ago",
        "Kitchen, Not reachable. Clippond isn't running there",
        "Office, Not reachable. Closed on that device",
        concat!(
            "Old laptop, Not reachable. No longer trusts this ",
            computer!()
        ),
    ] {
        assert!(said.iter().any(|s| s == row), "{row} is not in {said:#?}");
    }
}

#[gpui::test]
fn a_reader_hears_what_changes(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let sync = b.node("sync").unwrap();
    assert_eq!((sync.role.as_str(), sync.on), ("Switch", Some(true)));
    for id in ["summary", "last-status"] {
        assert!(b.node(id).unwrap().live, "{id}");
    }
    assert_eq!(b.says("summary"), "Connected to Phone");
    assert_eq!(
        b.says("last-status"),
        "Text · Received by Phone · 2 waiting"
    );

    let mut view = connected();
    view.paused = true;
    view.notices = vec![not_saved(3)];
    view.clipboard = Access::Denied;
    view.port = None;
    view.last = copied(vec![(2, Delivery::Sending { sent: 1, total: 3 })]);
    b.view(view);
    assert_eq!(b.says("summary"), "Paused. Nothing is sent or received.");
    assert_eq!(b.node("sync").unwrap().on, Some(false));
    // Not every percent.
    assert_eq!(b.says("last-status"), "Text · Sending to Phone");
    for id in ["no-access", "no-port", "NamedInteger(\"notice\", 3)"] {
        assert!(b.node(id).unwrap().live, "{id}");
    }
    assert!(b.says("no-access").contains("System Settings"));
    // The icon says as much to someone who never opens the popup.
    let Status {
        paused: dimmed,
        words: help,
        ..
    } = b.popup.update(b.cx, |p, cx| p.status(cx));
    assert!(dimmed && help.starts_with("Paused."), "{help}");
    assert!(help.contains("doesn't let Clippond read"), "{help}");
}

#[gpui::test]
fn says_why_it_cannot_start(cx: &mut TestAppContext) {
    let mut b = bench(cx, first_run());
    let why = "Another Clippond is running and doesn't answer.";
    b.popup.update(b.cx, |p, cx| p.failed(why.into(), cx));
    let note = b.node("failed").unwrap();
    assert!(note.live && note.value.contains(why), "{note:?}");
    let help = b.popup.update(b.cx, |p, cx| p.status(cx)).words;
    assert_eq!(help, format!("Clippond can't start. {why}"));
    b.tab_to("quit");
    b.keys("enter");
    assert_eq!(b.said.take(), [PopupEvent::Quit]);
}

#[gpui::test]
fn nothing_copied_can_be_found_once_it_is_closed(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    assert_eq!(b.says("last-text"), "Meet at the north entrance at 18:30");
    b.show(false);
    assert!(b.node("last-text").is_none());
}
