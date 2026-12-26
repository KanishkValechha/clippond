//! Notices, and help with what keeps things from working.

use super::*;

#[gpui::test]
fn notices_offer_what_helps(cx: &mut TestAppContext) {
    use NoticeKind::*;
    let mut b = bench(cx, connected());
    let (air, name) = (DeviceId([4; 32]), || "MacBook Air".to_string());
    let by = || Some("Phone".to_string());
    for (kind, start, actions) in [
        (
            DeviceAdded {
                device: air,
                name: name(),
                by: None,
                by_id: None,
            },
            "Paired with MacBook Air.",
            &["undo"][..],
        ),
        (
            DeviceAdded {
                device: air,
                name: name(),
                by: by(),
                by_id: Some(DeviceId([2; 32])),
            },
            "Phone added MacBook Air. If that wasn't you, remove Phone here too.",
            &["undo", "remove-by"],
        ),
        (
            DeviceRemoved {
                device: DeviceId([8; 32]),
                name: "Tablet".into(),
                by: by(),
                by_id: Some(DeviceId([2; 32])),
            },
            "Phone removed Tablet. If that wasn't you, remove Phone here too.",
            &["remove-by"],
        ),
        (
            RemovedByOther {
                name: "Tablet".into(),
            },
            concat!("Tablet removed this ", computer!(), "."),
            &[],
        ),
        (NotSaved, "Can't save to the disk.", &[]),
        (
            NotSent {
                why: api::NotSent::TooLarge,
            },
            "Not sent: it is over 50 MB.",
            &[],
        ),
        (
            NotSent {
                why: api::NotSent::Files,
            },
            "Not sent: files stay",
            &[],
        ),
        (
            NotSent {
                why: api::NotSent::AppDidNotAnswer,
            },
            "Not sent: the app you copied from",
            &[],
        ),
        (
            NotSent {
                why: api::NotSent::RewriteLoop,
            },
            "Not sent: another app",
            &[],
        ),
        (ClipboardFailed, "The clipboard failed once.", &[]),
    ] {
        let notices = vec![Notice {
            id: 1,
            at_ms: 0,
            kind,
            others: 0,
        }];
        b.view(View {
            notices,
            ..connected()
        });
        let words = b.says("NamedInteger(\"notice\", 1)");
        assert!(words.starts_with(start) && words.ends_with('.'), "{words}");
        for a in ["undo", "remove-by", "dismiss"] {
            let there = b.node(&format!("NamedInteger(\"{a}\", 1)")).is_some();
            assert_eq!(
                there,
                a == "dismiss" || actions.contains(&a),
                "{a} for {words}"
            );
        }
        b.asked();
        if actions.contains(&"undo") {
            b.tab_to("NamedInteger(\"undo\", 1)");
            b.keys("enter");
            let undo = Command::RemoveDevice {
                device: air,
                and_introduced: false,
            };
            assert_eq!(b.asked(), [undo, Command::DismissNotice { id: 1 }]);
        }
        if actions.contains(&"remove-by") {
            b.tab_to("NamedInteger(\"remove-by\", 1)");
            b.keys("enter");
            assert_eq!(b.says("title"), "Remove Phone?");
            b.go(Page::Home);
        }
    }
    // With the last pairing gone it is the pairing page that has to say why.
    let kind = RemovedByOther {
        name: "Phone".into(),
    };
    let notices = vec![Notice {
        id: 2,
        at_ms: 0,
        kind,
        others: 0,
    }];
    b.view(View {
        notices,
        ..offering()
    });
    assert_eq!(b.says("title"), "Pair a device");
    assert!(b.says("NamedInteger(\"notice\", 2)").starts_with(concat!(
        "Phone removed this ",
        computer!(),
        "."
    )));
}

#[gpui::test]
fn helps_with_the_clipboard_until_it_is_allowed(cx: &mut TestAppContext) {
    let denied = View {
        clipboard: Access::NeedsUser,
        ..connected()
    };
    let nothing = Vec::<String>::new();
    let mut b = bench(cx, denied.clone());
    assert_eq!(b.system.asked(), nothing, "nothing happens by itself");
    let start = [
        "watch the clipboard: true",
        "ask for the clipboard",
        "settings: Clipboard",
    ];
    b.tab_to("fix-access");
    b.keys("enter");
    assert_eq!(b.system.asked(), start);
    assert!(b.says("no-access").contains("Choose “Always Allow”"));
    // System Settings comes to the front, and it goes on looking.
    b.show(false);
    b.view(denied.clone());
    assert_eq!(b.system.asked(), nothing);
    b.view(connected());
    assert_eq!(b.system.asked(), ["watch the clipboard: false"]);
    b.show(true);
    assert!(b.node("no-access").is_none());
    // Somebody who changes their mind isn't watched for ever.
    b.view(denied);
    b.tab_to("fix-access");
    b.keys("enter");
    assert_eq!(b.system.asked(), start);
    b.cx.executor().advance_clock(Duration::from_secs(301));
    b.cx.run_until_parked();
    assert_eq!(b.system.asked(), ["watch the clipboard: false"]);
}

#[gpui::test]
fn says_when_it_is_kept_off_the_network(cx: &mut TestAppContext) {
    let refused = |v: View| View {
        network_refused: true,
        ..v
    };
    let mut b = bench(cx, refused(offering()));
    if cfg!(target_os = "macos") {
        assert!(b.says("no-network").contains("Local Network"));
        b.tab_to("fix-network");
        b.keys("enter");
        assert_eq!(b.system.asked(), ["settings: LocalNetwork"]);
    } else {
        assert!(b.says("no-network").contains("firewall"));
        assert!(b.node("fix-network").is_none());
    }
    // Also beside the error that comes of it.
    b.go(Page::Join(None));
    b.view(View {
        attempt: Some(PairingAttempt::Failed {
            why: PairingError::Unreachable,
        }),
        ..refused(offering())
    });
    assert!(b.node("wrong").is_some() && b.node("no-network").is_some());
    // Nothing needs explaining while something works, over a VPN perhaps.
    b.go(Page::Home);
    b.view(refused(connected()));
    b.go(Page::Home);
    assert!(b.node("no-network").is_none());
}

#[gpui::test]
fn a_notice_goes_by_ids_and_not_by_names(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let added = |others| Notice {
        id: 1,
        at_ms: 0,
        kind: NoticeKind::DeviceAdded {
            device: DeviceId([4; 32]),
            name: "MacBook Air".into(),
            by: Some("Phone".into()),
            by_id: Some(DeviceId([2; 32])),
        },
        others,
    };
    // The one that did it is called something else now, and another has its name.
    let mut renamed = connected();
    renamed.devices[0].name = "Pixel".into();
    renamed.devices[1].name = "Phone".into();
    renamed.notices = vec![added(0)];
    b.view(renamed.clone());
    b.tab_to("NamedInteger(\"remove-by\", 1)");
    b.keys("enter");
    assert_eq!(b.says("title"), "Remove Pixel?");
    // It is about what that one added, so those go too unless the user objects.
    assert_eq!(b.node("introduced").unwrap().on, Some(true));
    b.go(Page::Home);
    renamed.devices.remove(0);
    b.view(renamed);
    assert!(b.node("NamedInteger(\"remove-by\", 1)").is_none());

    // Undo would take back one of several.
    let mut several = connected();
    several.notices = vec![added(3)];
    b.view(several.clone());
    assert!(b.node("NamedInteger(\"undo\", 1)").is_none());
    assert!(b.node("NamedInteger(\"remove-by\", 1)").is_some());
    b.asked();
    several.devices.remove(2);
    b.view(several);
    assert!(b.node("NamedInteger(\"notice\", 1)").is_some());
    assert_eq!(b.asked(), []);
}
