//! The page after pairing.

use super::*;

#[gpui::test]
fn a_tick_only_for_what_has_arrived(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    let added = Notice {
        id: 5,
        at_ms: 0,
        kind: NoticeKind::DeviceAdded {
            device: DeviceId([2; 32]),
            name: "Phone".into(),
            by: None,
            by_id: None,
        },
        others: 0,
    };
    let with = |last| View {
        last,
        notices: vec![added.clone()],
        devices: vec![device(2, "Phone", "Android", DeviceState::Connected)],
        ..first_run()
    };
    b.asked();
    b.view(with(None));
    assert_eq!(b.says("title"), "Paired with Phone");
    // The page says it already.
    assert_eq!(b.asked(), [Command::DismissNotice { id: 5 }]);
    let wants = "Copy something on either device.";
    assert_eq!(b.says("first-clip"), wants);
    for on_its_way in [
        Delivery::Waiting,
        Delivery::Sending { sent: 9, total: 9 },
        Delivery::Retrying,
    ] {
        b.view(with(copied(vec![(2, on_its_way)])));
        assert_eq!(b.says("first-clip"), wants, "{on_its_way:?}");
    }
    // Somebody else has it, which proves nothing about the phone.
    b.arrives(3, Direction::Outgoing);
    assert_eq!(b.says("first-clip"), wants);
    // To copy something, people leave.
    b.show(false);
    b.show(true);
    assert_eq!(b.says("first-clip"), wants);
    b.arrives(2, Direction::Outgoing);
    let done = b.node("first-clip").unwrap();
    assert!(done.live);
    assert_eq!(done.value, "It works. Phone has received a clip.");
    // It stays so, whatever is copied next.
    b.view(with(copied(vec![(2, Delivery::Waiting)])));
    b.arrives(2, Direction::Incoming);
    assert_eq!(b.says("first-clip"), "It works. Phone has received a clip.");
    // Seen once, it has served its purpose.
    b.show(false);
    b.show(true);
    assert_eq!(b.says("title"), "Clippond");

    // Gone and paired again, it starts anew.
    b.view(offering());
    b.view(with(None));
    assert_eq!(b.says("first-clip"), wants);
    b.arrives(2, Direction::Incoming);
    assert_eq!(b.says("first-clip"), "It works. A clip came from Phone.");
}

#[gpui::test]
fn the_first_copy_says_what_is_in_its_way(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    let with = |phone: Device, last| View {
        last,
        devices: vec![phone],
        ..first_run()
    };
    let phone = || device(2, "Phone", "Android", DeviceState::Connected);
    b.view(with(phone(), None));
    let refused = |reason| copied(vec![(2, Delivery::Refused { reason })]);
    for (reason, words) in [
        (
            RefusedBecause::Failed,
            "Phone could not take it. Copy something else.",
        ),
        (
            RefusedBecause::TooLarge,
            "Phone can't take anything that large. Copy something else.",
        ),
    ] {
        b.view(with(phone(), refused(reason)));
        assert_eq!(b.says("first-clip"), words);
    }
    let mut paused = phone();
    paused.paused = true;
    b.view(with(paused, None));
    assert_eq!(
        b.says("first-clip"),
        "Phone is paused. Resume it there first."
    );
    b.view(with(
        device(2, "Phone", "Android", DeviceState::Reconnecting),
        None,
    ));
    assert_eq!(b.says("first-clip"), "Waiting for Phone to connect.");
    // One came, and the clipboard here is stuck.
    b.view(with(phone(), None));
    b.lands(2);
    assert_eq!(b.says("first-clip"), "Copy something on either device.");
    b.cx.executor().advance_clock(Duration::from_millis(4100));
    assert_eq!(
        b.says("first-clip"),
        "A clip came from Phone, but the clipboard here didn't take it. Copy it again."
    );
    // It has the content, and that isn't enough.
    b.view(with(phone(), copied(vec![(2, Delivery::Received)])));
    assert!(!b.says("first-clip").starts_with("It works"));
    // Why something copied here went nowhere.
    for (why, words) in [
        (api::NotSent::TooLarge, "Not sent: it is over 50 MB."),
        (
            api::NotSent::Files,
            concat!("Not sent: files stay on this ", computer!()),
        ),
        (
            api::NotSent::AppDidNotAnswer,
            "Not sent: the app you copied from",
        ),
    ] {
        b.view(View {
            notices: vec![Notice {
                id: 4,
                at_ms: 0,
                kind: NoticeKind::NotSent { why },
                others: 0,
            }],
            ..with(phone(), None)
        });
        let notice = b.node("NamedInteger(\"notice\", 4)").unwrap();
        assert!(notice.live && notice.value.starts_with(words), "{notice:?}");
    }
    // What is wrong with this Mac, as on the other pages.
    b.view(View {
        paused: true,
        clipboard: Access::Denied,
        port: None,
        ..with(phone(), None)
    });
    for id in ["no-access", "no-port", "paused"] {
        assert!(b.node(id).unwrap().live, "{id}");
    }
    b.asked();
    b.tab_to("resume");
    b.keys("enter");
    assert_eq!(b.asked(), [Command::SetPaused { paused: false }]);
    b.tab_to("fix-access");
    b.keys("enter");
    assert_eq!(b.system.asked().len(), 3);
}
