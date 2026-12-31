//! What only a picture shows, and the pictures for the documentation.

use super::{drawing::*, *};
use std::path::Path;

#[test]
fn what_only_a_picture_shows() {
    let cx = &mut drawing();
    let theme = Theme::standard(false);
    // The ring around whatever the keyboard is on.
    let plain = draw(cx, &scene(connected()), theme);
    let (width, height) = (320., plain.height() as f32 / 2.);
    for tabs in ["tab", "tab tab", "tab tab tab", "tab tab tab tab"] {
        let keys = Scene {
            keys: tabs,
            ..scene(connected())
        };
        let ringed = draw(cx, &keys, theme);
        let changed = differ(&plain, &ringed, 0., 0., width, height);
        assert!(
            changed > 200,
            "{changed} pixels show the focus after {tabs}"
        );
    }
    // A title is there once. To its right is nothing, up to the settings icon.
    let page = |page: Page| Scene {
        page,
        ..scene(connected())
    };
    let phone = DeviceId([2; 32]);
    for (shown, from) in [
        (scene(connected()), 86.),
        (scene(offering()), 110.),
        (page(Page::Remove(phone)), 132.),
        (page(Page::Paired(phone)), 148.),
    ] {
        // Those are for the Mac's font. Elsewhere it may be any, and wider.
        let from = from * if cfg!(target_os = "macos") { 1. } else { 1.15 };
        let image = draw(cx, &shown, theme);
        let blank = blank(&image);
        let more = differ(&image, &blank, from, 16., 280. - from, 28.);
        let title = differ(&image, &blank, 16., 16., from - 16., 28.);
        assert!(
            more == 0 && title > 100,
            "{more} after {from}, {title} before"
        );
    }
    // However long a name is, one can see that it is a question.
    let mut long = |name: &str| {
        let mut view = connected();
        view.devices[0].name = name.into();
        let asks = Scene {
            page: Page::Remove(phone),
            ..scene(view)
        };
        draw(cx, &asks, theme)
    };
    let (a, b) = (long(&"W".repeat(60)), long(&"W".repeat(61)));
    assert_eq!(differ(&a, &b, 0., 0., 320., 44.), 0);
    let blank = blank(&a);
    // The last ten points are the question mark, which is no wider.
    let mark = differ(&a, &blank, 294., 16., 10., 28.);
    assert!((20..200).contains(&mark), "{mark}");
    // A long platform leaves room for the name.
    let near = |platform| {
        let nearby = vec![near(1, "Workshop", platform)];
        scene(View {
            nearby,
            ..offering()
        })
    };
    let short = draw(cx, &near("Linux"), theme);
    let long = draw(cx, &near("SomeVeryLongDistributionNameLinux 26.04"), theme);
    assert_eq!(short.dimensions(), long.dimensions());
    let bottom = short.height() as f32 / 2. - 110.;
    assert!(differ(&short, &long, 0., bottom, width, 60.) > 50);
    assert_eq!(differ(&short, &long, 0., bottom, 110., 60.), 0);
}

/// Nothing but the ground. It is taken from the top, where no corner is round.
fn blank(like: &image::RgbaImage) -> image::RgbaImage {
    let ground = *like.get_pixel(40, 8);
    image::RgbaImage::from_pixel(like.width(), like.height(), ground)
}

#[test]
#[ignore = "writes docs/screenshots"]
fn pictures() {
    let cx = &mut drawing();
    // The documentation shows the Mac.
    let to = if cfg!(target_os = "macos") {
        "../../docs/screenshots"
    } else {
        "../../target/screenshots"
    };
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(to);
    std::fs::create_dir_all(&dir).unwrap();
    let nearby = |n: usize| View {
        nearby: [
            ("Workshop", "Linux"),
            ("Studio display", "macOS"),
            ("Living room", "Linux"),
            ("Server", "SomeVeryLongDistributionName 26.04"),
            ("Office", "Linux"),
            ("Old laptop", "Linux"),
        ][..n]
            .iter()
            .enumerate()
            .map(|(i, (name, platform))| near(i, name, platform))
            .collect(),
        ..offering()
    };
    let failed = |why| View {
        attempt: Some(PairingAttempt::Failed { why }),
        ..first_run()
    };
    let trouble = View {
        clipboard: Access::Denied,
        notices: vec![not_saved(1)],
        ..connected()
    };
    let mut older = connected();
    older.devices[0].has_older_clip = true;
    let added = View {
        notices: vec![
            Notice {
                id: 1,
                at_ms: 0,
                kind: NoticeKind::DeviceAdded {
                    device: DeviceId([4; 32]),
                    name: "MacBook Air".into(),
                    by: Some("Phone".into()),
                    by_id: Some(DeviceId([2; 32])),
                },
                others: 0,
            },
            Notice {
                id: 2,
                at_ms: 0,
                kind: NoticeKind::NotSent {
                    why: api::NotSent::Files,
                },
                others: 0,
            },
        ],
        ..connected()
    };
    let mut long_name = connected();
    long_name.devices[0].name = "The old computer in the workshop upstairs".into();
    let scenes = [
        ("pairing", scene(offering())),
        ("pairing-nearby", scene(nearby(1))),
        ("pairing-many-nearby", scene(nearby(6))),
        ("connected", scene(connected())),
        (
            "device-opened",
            Scene {
                keys: "tab tab down down enter",
                ..scene(connected())
            },
        ),
        ("every-state", scene(all_states())),
        (
            "small-screen",
            Scene {
                room: Some(480.),
                ..scene(all_states())
            },
        ),
        (
            "wrong-code",
            Scene {
                page: Page::Join(None),
                typed: Some(("192.168.1.24:48653", "482913")),
                ..scene(failed(PairingError::WrongCode))
            },
        ),
        ("no-access", scene(trouble)),
        (
            "settings",
            Scene {
                page: Page::Settings,
                ..scene(connected())
            },
        ),
        (
            "paired",
            Scene {
                view: View {
                    last: None,
                    ..connected()
                },
                before: Some(offering()),
                ..scene(connected())
            },
        ),
        (
            "paired-refused",
            Scene {
                before: Some(offering()),
                ..scene(View {
                    paused: true,
                    last: copied(vec![(
                        2,
                        Delivery::Refused {
                            reason: RefusedBecause::TooLarge,
                        },
                    )]),
                    ..connected()
                })
            },
        ),
        (
            "paired-works",
            Scene {
                arrived: Some(Direction::Outgoing),
                before: Some(offering()),
                ..scene(connected())
            },
        ),
        (
            "remove",
            Scene {
                page: Page::Remove(DeviceId([2; 32])),
                ..scene(connected())
            },
        ),
        (
            "link-opened",
            Scene {
                open_link: Some(
                    "clippond://pair?v=1&k=3q2-7wABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhs&\
                     s=AAECAwQFBgcICQoLDA0ODw&\
                     a=192.168.1.24:48653,8.8.4.4:48653,vpn:100.64.1.2:48653&e=1798200000",
                ),
                ..scene(connected())
            },
        ),
        (
            "remove-long-name",
            Scene {
                page: Page::Remove(DeviceId([2; 32])),
                ..scene(long_name)
            },
        ),
        (
            "row-not-reachable",
            Scene {
                keys: "tab tab enter",
                ..scene(View {
                    devices: vec![unreachable(2, "Kitchen", Unreachable::NotRunning)],
                    last: None,
                    ..connected()
                })
            },
        ),
        (
            "fetching",
            Scene {
                keys: "tab tab enter tab enter",
                ..scene(older.clone())
            },
        ),
        (
            "settings-approval",
            Scene {
                page: Page::Settings,
                at_login: AtLogin::NeedsApproval,
                ..scene(connected())
            },
        ),
        (
            "settings-unavailable",
            Scene {
                page: Page::Settings,
                at_login: AtLogin::Unavailable("Move Clippond to the Applications folder first."),
                ..scene(connected())
            },
        ),
        ("notices", scene(added)),
        (
            "no-network",
            scene(View {
                network_refused: true,
                ..offering()
            }),
        ),
        (
            "allowing",
            Scene {
                keys: "tab tab enter",
                ..scene(View {
                    clipboard: Access::Denied,
                    ..connected()
                })
            },
        ),
        (
            "last-clip",
            Scene {
                keys: "tab tab enter",
                ..scene(older)
            },
        ),
    ];
    let scenes: Vec<_> = scenes.into_iter().chain(updates::scenes()).collect();
    for (name, scene) in &scenes {
        for (look, theme) in [
            ("light", Theme::standard(false)),
            ("dark", Theme::standard(true)),
        ] {
            let image = draw(cx, scene, theme);
            image.save(dir.join(format!("{name}-{look}.png"))).unwrap();
        }
    }
    let more = Theme {
        contrast: true,
        ..Theme::standard(false)
    };
    let image = draw(cx, &scene(connected()), more.readable());
    image.save(dir.join("connected-contrast.png")).unwrap();
}
