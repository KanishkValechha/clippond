//! New versions, from the switches to the restart.

use super::{drawing::*, *};
use crate::updates::{
    Doing, Trouble,
    tests::{self as updates, NEW, World},
    this_version,
};
use clippond_update::{Found, News};
use std::sync::atomic::Ordering::Relaxed;

pub(super) use crate::updates::tests::Stage;

/// With an updater, and what it sees of the world.
fn with_updates<'a>(b: &mut Bench<'a>, world: Arc<World>) -> updates::Bench {
    b.cx.executor().allow_parking();
    let u = updates::bench(world, b.cx);
    let updater = u.updater.clone();
    b.popup.update(b.cx, |p, cx| p.use_updates(updater, cx));
    b.cx.run_until_parked();
    u
}

/// Until nothing takes time any more.
fn settle(b: &mut Bench, u: &updates::Bench) {
    for _ in 0..2000 {
        b.cx.run_until_parked();
        let doing = b.cx.read(|cx| u.updater.read(cx).doing());
        if !matches!(doing, Doing::Looking | Doing::Fetching(_)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("it never ends");
}

fn press(b: &mut Bench, u: &updates::Bench, id: &str) {
    b.tab_to(id);
    b.keys("enter");
    settle(b, u);
}

/// There is a new version, and what becomes of it is up to the user.
fn finds_one(b: &mut Bench, u: &updates::Bench) {
    u.updater.update(b.cx, |u, cx| {
        u.set_by_itself(false, cx);
        u.look(true, cx);
    });
    settle(b, u);
}

#[gpui::test]
fn both_switches_are_on_until_somebody_turns_them_off(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let u = with_updates(&mut b, World::new());
    assert!(b.node("update").is_none(), "it asks nothing");
    b.keys("cmd-,");
    assert!(b.says("look-note").contains("GitHub"));
    for switch in ["look", "by-itself"] {
        assert_eq!(b.node(switch).unwrap().on, Some(true));
    }
    press(&mut b, &u, "by-itself");
    assert_eq!(b.node("by-itself").unwrap().on, Some(false));
    press(&mut b, &u, "look");
    assert_eq!(b.node("look").unwrap().on, Some(false));
    assert!(b.node("by-itself").is_none());
    assert_eq!(u.world.done(), [""; 0]);
    press(&mut b, &u, "look");
    assert_eq!(u.world.done(), ["update.json"]);
}

#[gpui::test]
fn offers_what_it_found(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let u = with_updates(&mut b, World::new());
    finds_one(&mut b, &u);
    let said = b.says("update");
    assert_eq!(said, format!("Clippond {NEW} is out. Faster."));
    let status = b.popup.update(b.cx, |p, cx| p.status(cx));
    assert!(status.has_news && status.words.ends_with(&format!("Clippond {NEW} is out.")));
    press(&mut b, &u, "update-page");
    let page = format!("page: https://github.com/KanishkValechha/clippond/releases/tag/v{NEW}");
    assert_eq!(b.system.asked(), [page]);
    assert_eq!(b.said.take(), [PopupEvent::Close]);

    // Where the package manager brings it, there is nothing to install.
    u.world.can_install.store(false, Relaxed);
    u.world.comes_with_system.store(true, Relaxed);
    b.go(Page::Home);
    assert!(b.says("update").ends_with("with your next system update."));
    assert!(b.node("update-now").is_none());
    press(&mut b, &u, "update-skip");
    assert!(b.node("update").is_none());
    assert!(!b.popup.update(b.cx, |p, cx| p.status(cx)).has_news);
}

#[gpui::test]
fn installs_on_one_press_and_says_what_it_waits_for(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let u = with_updates(&mut b, World::new());
    finds_one(&mut b, &u);
    u.moment.set(crate::updates::Moment {
        busy: true,
        ..Default::default()
    });
    press(&mut b, &u, "update-now");
    assert!(
        b.says("update")
            .contains("as soon as no clip is on its way")
    );
    assert!(b.node("restart").is_none());
}

#[gpui::test]
fn says_what_went_wrong(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let u = with_updates(&mut b, World::new());
    finds_one(&mut b, &u);
    u.world.answers.lock().unwrap()[1] = b"bad".into();
    press(&mut b, &u, "update-now");
    assert_eq!(b.says("update"), words::trouble(Trouble::NotOurs));
    assert!(b.node("update-page").is_none());
    // And it works the second time.
    u.world.answers.lock().unwrap()[1] = b"new".into();
    press(&mut b, &u, "update-now");
    assert!(b.says("update").contains("restarts"));
}

#[gpui::test]
fn check_now_says_how_that_went(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let u = with_updates(&mut b, World::new());
    b.keys("cmd-,");
    assert_eq!(b.says("checked"), "Not checked yet");
    u.world.offline.store(true, Relaxed);
    press(&mut b, &u, "check");
    assert_eq!(b.says("checked"), "GitHub can't be reached.");
    u.world.offline.store(false, Relaxed);
    press(&mut b, &u, "check");
    assert_eq!(b.says("checked"), "There is a new version.");
    assert!(b.says("update").contains(NEW));
    let same = clippond_update::testing::release(&this_version().to_string());
    u.world.answers.lock().unwrap()[0] = u.world.server.sign(&same);
    press(&mut b, &u, "check");
    // Signed by us, but from before the one it has seen.
    assert_eq!(b.says("checked"), words::trouble(Trouble::Server));

    // For someone who starts with that one it is.
    let u = with_updates(&mut b, World::new());
    u.world.answers.lock().unwrap()[0] = u.world.server.sign(&same);
    press(&mut b, &u, "check");
    assert_eq!(b.says("checked"), "This is the newest version.");
    // That was true then. Later it only says when.
    b.show(false);
    b.show(true);
    b.keys("cmd-,");
    assert!(b.says("checked").starts_with("Last checked"));
}

#[gpui::test]
fn the_last_update_does_not_hide_the_next(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let updated = Stage {
        allowed: true,
        offer: None,
        doing: Doing::Nothing,
        asked: false,
        can_install: true,
        news: Some(News::Updated),
    };
    let next = Stage {
        offer: Some((NEW, 0)),
        ..updated
    };
    for (stage, says) in [(updated, "was updated"), (next, "is out")] {
        let updater = stage.pose(updates::NOW, b.cx);
        b.popup.update(b.cx, |p, cx| p.use_updates(updater, cx));
        b.cx.run_until_parked();
        assert!(b.says("update").contains(says));
    }
}

#[gpui::test]
fn a_restart_is_offered_once_the_package_was_replaced(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let u = with_updates(&mut b, World::new());
    u.world.was_replaced.store(true, Relaxed);
    u.moment.set(crate::updates::Moment {
        popup_shown: true,
        ..Default::default()
    });
    b.show(false);
    b.show(true);
    settle(&mut b, &u);
    assert!(b.says("update").contains("after a restart"));
    press(&mut b, &u, "restart");
    assert_eq!(u.world.done(), ["hand over"]);
}

#[test]
fn pairing_that_is_over_is_no_reason_to_wait() {
    let pairing = |attempt| {
        let view = View {
            attempt: Some(attempt),
            ..connected()
        };
        crate::updates::Moment::new(&view, false, false).pairing
    };
    assert!(pairing(PairingAttempt::Connecting));
    let why = PairingError::BadLink;
    assert!(!pairing(PairingAttempt::Failed { why }));
}

/// One picture of each thing that it can say.
pub(super) fn scenes() -> Vec<(&'static str, Scene)> {
    let found = Stage {
        allowed: true,
        offer: Some(("1.0.0", 3 * 3_600_000)),
        doing: Doing::Nothing,
        asked: false,
        can_install: true,
        news: None,
    };
    let bare = Stage {
        offer: None,
        ..found
    };
    let off = Stage {
        allowed: false,
        ..bare
    };
    let home = [
        ("update-offered", found),
        (
            "update-offered-package",
            Stage {
                can_install: false,
                ..found
            },
        ),
        (
            "update-fetching",
            Stage {
                doing: Doing::Fetching(42),
                asked: true,
                ..found
            },
        ),
        (
            "update-waiting",
            Stage {
                doing: Doing::Ready,
                asked: true,
                ..found
            },
        ),
        (
            "update-restart",
            Stage {
                doing: Doing::Ready,
                can_install: false,
                ..bare
            },
        ),
        (
            "update-failed",
            Stage {
                doing: Doing::Failed(Trouble::NotOurs),
                asked: true,
                ..found
            },
        ),
        (
            "updated",
            Stage {
                news: Some(News::Updated),
                ..bare
            },
        ),
        (
            "update-taken-back",
            Stage {
                news: Some(News::WouldNotStart("1.0.0".parse().unwrap())),
                ..bare
            },
        ),
    ];
    let settings = [
        ("settings-updates-off", off),
        (
            "settings-updates-newest",
            Stage {
                doing: Doing::Looked(Ok(Found::Newest)),
                ..bare
            },
        ),
        ("settings-updates-offered", found),
        (
            "settings-updates-package",
            Stage {
                can_install: false,
                ..bare
            },
        ),
    ];
    let picture = |page: Page| {
        move |(name, stage)| {
            let scene = Scene {
                page: page.clone(),
                update: Some(stage),
                ..scene(connected())
            };
            (name, scene)
        }
    };
    let home = home.into_iter().map(picture(Page::Home));
    let settings = settings.into_iter().map(picture(Page::Settings));
    home.chain(settings).collect()
}
