//! Every control by keyboard, and the focus when controls go away.

use super::*;

#[gpui::test]
fn every_control_is_a_tab_away(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    assert_eq!(b.focused(), "popup");
    assert_eq!(b.tab_order(), ["settings", "copy", "enter"]);
    b.keys("shift-tab");
    assert_eq!(b.focused(), "enter");
    b.keys("space");
    assert_eq!(b.says("title"), concat!("Pair from this ", computer!()));
    // Straight into the field, and then on from there.
    assert_eq!(b.focused(), "link");
    assert_eq!(b.tab_order(), ["code", "pair", "back", "settings", "link"]);

    b.view(View {
        notices: vec![not_saved(9)],
        ..connected()
    });
    b.go(Page::Home);
    let phone = DeviceId([2; 32]).to_text();
    let dismiss = "NamedInteger(\"dismiss\", 9)";
    assert_eq!(b.tab_order(), ["settings", dismiss, &phone, "add", "sync"]);
    b.asked();
    b.tab_to(dismiss);
    b.keys("enter");
    assert_eq!(b.asked(), [Command::DismissNotice { id: 9 }]);
    b.tab_to("sync");
    b.keys("space");
    assert_eq!(b.asked(), [Command::SetPaused { paused: true }]);
}

#[gpui::test]
fn devices_work_by_keyboard(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let id = |n: u8| DeviceId([n; 32]).to_text();
    let detail = |n: u8| format!("{}-detail", id(n));
    b.tab_to(&id(2));
    // Neither end leads out of the list.
    b.keys("up");
    assert_eq!(b.focused(), id(2));
    b.keys("down down down");
    assert_eq!(b.focused(), id(4));
    assert!(b.node(&detail(4)).is_none());
    b.keys("enter");
    // The parts that don't fit into one line.
    let more = b.node(&detail(4)).unwrap();
    assert!(more.live);
    assert_eq!(more.value, "macOS. Added by Phone. Clippond 0.1.2.");
    b.keys("space");
    assert!(b.node(&detail(4)).is_none());
    // Tab goes on from the list, and comes back to the same row.
    b.keys("tab");
    assert_eq!(b.focused(), "add");
    b.keys("shift-tab");
    assert_eq!(b.focused(), id(4));
    b.keys("up space");
    assert_eq!((b.focused(), b.node(&detail(3)).is_some()), (id(3), true));
    // Another order of the same devices.
    let mut turned = connected();
    turned.devices.reverse();
    b.view(turned);
    assert_eq!((b.focused(), b.node(&detail(3)).is_some()), (id(3), true));
    // That one is removed elsewhere.
    let mut fewer = connected();
    fewer.devices.retain(|d| d.name != "Workshop");
    b.view(fewer);
    b.keyboard_lives();
}

#[gpui::test]
fn escape_closes_and_the_usual_shortcuts_work(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    b.keys("escape");
    b.keys("cmd-w");
    b.keys("cmd-q");
    assert_eq!(
        b.said.take(),
        [PopupEvent::Close, PopupEvent::Close, PopupEvent::Quit]
    );
    b.keys("cmd-,");
    assert_eq!(b.says("title"), "Settings");
    // From inside a field too.
    b.go(Page::Join(None));
    b.keys("escape");
    assert_eq!(b.said.take(), [PopupEvent::Close]);
}

/// The six cases in which the control with the focus goes away.
mod the_keyboard_goes_on {
    use super::*;

    fn paired() -> View {
        let attempt = Some(PairingAttempt::Paired {
            device: DeviceId([2; 32]),
            name: "Phone".into(),
        });
        View {
            attempt,
            ..connected()
        }
    }

    #[gpui::test]
    fn after_pairing_from_the_code_field(cx: &mut TestAppContext) {
        let mut b = bench(cx, offering());
        b.go(Page::Join(None));
        b.cx.simulate_input("192.168.1.9:48653");
        b.keys("tab");
        b.cx.simulate_input("123456");
        b.keys("enter");
        assert_eq!(b.focused(), "code");
        b.view(paired());
        assert_eq!(b.says("title"), "Paired with Phone");
        b.keyboard_lives();
    }

    #[gpui::test]
    fn when_the_other_side_pairs(cx: &mut TestAppContext) {
        let mut b = bench(cx, offering());
        b.tab_to("enter");
        b.view(connected());
        assert_eq!(b.says("title"), "Paired with Phone");
        b.keyboard_lives();
    }

    #[gpui::test]
    fn when_pair_turns_into_connecting(cx: &mut TestAppContext) {
        let mut b = bench(cx, offering());
        b.go(Page::Join(None));
        b.tab_to("pair");
        let attempt = Some(PairingAttempt::Connecting);
        b.view(View {
            attempt,
            ..offering()
        });
        // Return again would otherwise take back what it has just started.
        assert_eq!(b.focused(), "popup");
        b.asked();
        b.keys("enter space");
        assert_eq!(b.asked(), []);
        b.tab_to("cancel");
        b.keys("enter");
        assert_eq!(b.asked(), [Command::CancelPairing]);
        b.view(offering());
        assert_eq!(b.focused(), "popup");
        b.keyboard_lives();
    }

    #[gpui::test]
    fn after_a_notice_is_dismissed(cx: &mut TestAppContext) {
        let mut b = bench(cx, connected());
        let notices = |ids: &[u64]| View {
            notices: ids.iter().map(|id| not_saved(*id)).collect(),
            ..connected()
        };
        b.view(notices(&[8, 9]));
        b.tab_to("NamedInteger(\"dismiss\", 8)");
        b.view(notices(&[9]));
        assert_eq!(b.focused(), "NamedInteger(\"dismiss\", 9)");
        b.view(notices(&[]));
        assert_eq!(b.focused(), "popup");
        b.keyboard_lives();
    }

    #[gpui::test]
    fn after_a_new_code_is_asked_for(cx: &mut TestAppContext) {
        let mut spent = offering();
        spent.pairing.as_mut().unwrap().code = None;
        let mut b = bench(cx, spent);
        assert!(b.node("code-shown").is_none() && b.node("code-spent").unwrap().live);
        b.tab_to("new-code");
        b.keys("enter");
        assert_eq!((b.engine.holds.get(), b.engine.held.get()), (1, 2));
        b.view(offering());
        assert!(b.node("new-code").is_none());
        b.keyboard_lives();
    }

    #[gpui::test]
    fn when_a_link_hides_the_code_field(cx: &mut TestAppContext) {
        let mut b = bench(cx, offering());
        b.clipboard.user_copy(ClipData::text(LINK));
        b.go(Page::Join(None));
        // The paste arrives when the focus has moved on already.
        b.cx.simulate_keystrokes(&format!("{} tab", here("cmd-v")));
        assert!(b.node("code").is_none());
        assert_eq!(b.focused(), "popup");
        b.keyboard_lives();
    }
}

/// Return on "Dismiss", and once more by accident.
#[gpui::test]
fn return_twice_changes_nothing_else(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let added = |id| Notice {
        id,
        at_ms: 0,
        kind: NoticeKind::DeviceAdded {
            device: DeviceId([4; 32]),
            name: "MacBook Air".into(),
            by: Some("Phone".into()),
            by_id: Some(DeviceId([2; 32])),
        },
        others: 0,
    };
    let with = |notices: Vec<Notice>| View {
        notices,
        ..connected()
    };
    b.view(with(vec![not_saved(1), added(2), added(3)]));
    b.tab_to("NamedInteger(\"dismiss\", 2)");
    b.asked();
    b.keys("enter");
    b.view(with(vec![not_saved(1), added(3)]));
    assert_eq!(b.focused(), "NamedInteger(\"dismiss\", 3)");
    b.keys("enter");
    // The one before, as there is none after it.
    b.view(with(vec![not_saved(1)]));
    assert_eq!(b.focused(), "NamedInteger(\"dismiss\", 1)");
    b.keys("enter");
    b.view(with(vec![]));
    assert_eq!(b.focused(), "popup");
    b.keys("enter space");
    let dismissed = [2, 3, 1].map(|id| Command::DismissNotice { id });
    assert_eq!(b.asked(), dismissed);
    // From "Undo" it goes nowhere near another one.
    b.view(with(vec![added(4), added(5)]));
    b.tab_to("NamedInteger(\"undo\", 4)");
    b.view(with(vec![added(5)]));
    assert_eq!(b.focused(), "popup");
}
