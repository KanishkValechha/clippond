//! The updater against a pretend server, on a pretend system.

use super::*;
use clippond_update::testing::{Publisher, release};
use gpui::{AppContext, Entity, TestAppContext};
use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Instant,
};

pub const NOW: u64 = 1_800_000_000_000;
/// Newer than any we will ever test.
pub const NEW: &str = "99.0.0";

/// The world as the updater sees it.
#[derive(Default)]
pub struct World {
    pub server: Publisher,
    /// What the server has for `update.json`, and for anything else.
    pub answers: Mutex<[Vec<u8>; 2]>,
    pub offline: AtomicBool,
    /// It takes its time over `update.json` for as long as somebody holds this.
    pub slow: Mutex<()>,
    /// The same for the middle of any other file.
    pub halfway: Mutex<()>,
    pub can_install: AtomicBool,
    pub comes_with_system: AtomicBool,
    pub was_replaced: AtomicBool,
    /// Everything that was fetched, prepared or handed over.
    pub done: Mutex<Vec<String>>,
}

impl World {
    /// There is a new version, and it can be installed.
    pub fn new() -> Arc<Self> {
        let me = Self::default();
        *me.answers.lock().unwrap() = [me.server.sign(&release(NEW)), b"new".into()];
        me.can_install.store(true, Relaxed);
        Arc::new(me)
    }
    fn note(&self, what: &str) {
        self.done.lock().unwrap().push(what.into());
    }
    pub fn done(&self) -> Vec<String> {
        std::mem::take(&mut self.done.lock().unwrap())
    }
}

/// The same for the tests, which keep one end of it.
pub struct Fake(pub Arc<World>);

impl Outside for Fake {
    fn fetch(
        &self,
        url: &str,
        limit: u64,
        into: &mut dyn Write,
        so_far: &dyn Fn(u64),
    ) -> Result<(), Trouble> {
        self.0.note(url.rsplit('/').next().unwrap());
        if self.0.offline.load(Relaxed) {
            return Err(Trouble::Offline);
        }
        if url.ends_with("update.json") {
            drop(self.0.slow.lock().unwrap());
        }
        let [list, file] = self.0.answers.lock().unwrap().clone();
        let answer = if url.ends_with("update.json") {
            list
        } else {
            file
        };
        assert!(answer.len() as u64 <= limit);
        let (first, rest) = answer.split_at(1);
        into.write_all(first).map_err(|_| Trouble::Disk)?;
        so_far(1);
        if !url.ends_with("update.json") {
            drop(self.0.halfway.lock().unwrap());
        }
        into.write_all(rest).map_err(|_| Trouble::Disk)?;
        so_far(answer.len() as u64);
        Ok(())
    }
    fn can_install(&self, _: &Path) -> bool {
        self.0.can_install.load(Relaxed)
    }
    fn comes_with_system(&self) -> bool {
        self.0.comes_with_system.load(Relaxed)
    }
    fn was_replaced(&self) -> bool {
        self.0.was_replaced.load(Relaxed)
    }
    fn prepare(&self, file: &Path, version: Version, _: &Path) -> Result<(), Trouble> {
        assert_eq!(fs::read(file).unwrap(), b"new");
        self.0.note(&format!("prepare {version}"));
        Ok(())
    }
    fn hand_over(&self, _: &Path) -> Result<(), Trouble> {
        self.0.note("hand over");
        Ok(())
    }
}

pub struct Bench {
    pub world: Arc<World>,
    pub updater: Entity<Updater>,
    pub moment: Rc<Cell<Moment>>,
    clock: Rc<Cell<u64>>,
    profile: tempfile::TempDir,
    left: Rc<Cell<u32>>,
}

/// An updater that has just started, in a profile of its own.
pub fn bench(world: Arc<World>, cx: &mut impl AppContext) -> Bench {
    let profile = tempfile::tempdir().unwrap();
    let (moment, left) = (Rc::<Cell<Moment>>::default(), Rc::<Cell<u32>>::default());
    let system = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let kept = Updates::open(
        profile.path().join("updates.json"),
        world.server.source(),
        this_version(),
        &system,
        Version::default(),
        NOW,
    );
    let (outside, folder) = (Fake(world.clone()), profile.path().join("update"));
    let clock = Rc::new(Cell::new(NOW));
    let (now, leaves, time) = (moment.clone(), left.clone(), clock.clone());
    let updater = cx.new(|cx| {
        let moment = Box::new(move |_: &App| now.get());
        let me = cx.entity();
        cx.subscribe(&me, move |_, _, _: &Leave, _| leaves.set(leaves.get() + 1))
            .detach();
        Updater::new(
            kept,
            Arc::new(outside),
            folder,
            moment,
            Rc::new(move || time.get()),
            cx,
        )
    });
    Bench {
        world,
        updater,
        moment,
        clock,
        profile,
        left,
    }
}

/// How far an update is, for a picture.
#[derive(Clone, Copy)]
pub struct Stage {
    pub allowed: bool,
    /// The version on offer, found this long ago.
    pub offer: Option<(&'static str, u64)>,
    pub doing: Doing,
    pub asked: bool,
    pub can_install: bool,
    pub news: Option<News>,
}

impl Stage {
    pub fn pose(self, now: u64, cx: &mut impl AppContext) -> Entity<Updater> {
        let world = World::new();
        world.can_install.store(self.can_install, Relaxed);
        world.comes_with_system.store(!self.can_install, Relaxed);
        let updater = bench(world.clone(), cx).updater;
        updater.update(cx, |u, _| {
            u.kept.allow(self.allowed);
            if let Some((version, ago)) = self.offer {
                let mut found = release(version);
                found.notes = "Pictures arrive twice as fast.".into();
                let file = world.server.sign(&found);
                u.kept.answer(&file, true, now - ago).unwrap();
            }
            (u.doing, u.asked, u.news) = (self.doing, self.asked, self.news);
        });
        updater
    }
}

impl Bench {
    fn doing(&self, cx: &TestAppContext) -> Doing {
        cx.read(|cx| self.updater.read(cx).doing())
    }
    /// What takes long runs on a thread that GPUI doesn't know.
    fn until(&self, cx: &mut TestAppContext, what: impl Fn(Doing) -> bool) {
        let start = Instant::now();
        loop {
            cx.run_until_parked();
            let doing = self.doing(cx);
            if what(doing) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "still {doing:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    fn act(&self, cx: &mut TestAppContext, what: impl FnOnce(&mut Updater, &mut Context<Updater>)) {
        self.updater.update(cx, what);
        self.until(cx, |d| !matches!(d, Doing::Looking | Doing::Fetching(_)));
    }
    fn state(&self, cx: &TestAppContext) -> State {
        cx.read(|cx| self.updater.read(cx).state())
    }
    /// Minutes go by, and what is due happens.
    fn wait(&self, cx: &mut TestAppContext, minutes: u64) {
        for _ in 0..minutes {
            self.clock.set(self.clock.get() + TICK.as_millis() as u64);
            cx.executor().advance_clock(TICK);
            self.until(cx, |d| !matches!(d, Doing::Looking | Doing::Fetching(_)));
        }
    }
}

#[gpui::test]
fn a_fresh_app_keeps_itself_up_to_date(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let b = bench(World::new(), cx);
    b.wait(cx, 12);
    assert_eq!(b.world.done()[0], "update.json");
    assert_eq!(b.left.get(), 1);
}

#[gpui::test]
fn github_is_not_asked_after_a_no(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let b = bench(World::new(), cx);
    b.world.can_install.store(false, Relaxed);
    b.act(cx, |u, cx| u.allow(false, cx));
    b.wait(cx, 20);
    b.act(cx, |u, cx| u.popup_shown(true, cx));
    assert_eq!(b.world.done(), [""; 0]);
    b.act(cx, |u, cx| u.allow(true, cx));
    assert_eq!(b.world.done(), ["update.json"]);
    assert!(b.state(cx).offer.is_some());
    // Not again before tomorrow.
    b.wait(cx, 20);
    assert_eq!(b.world.done(), [""; 0]);
}

#[gpui::test]
fn one_press_brings_the_new_version(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let b = bench(World::new(), cx);
    b.act(cx, |u, cx| u.look(true, cx));
    assert_eq!(b.doing(cx), Doing::Looked(Ok(Found::Newer)));
    b.moment.set(Moment {
        busy: true,
        ..Default::default()
    });
    b.act(cx, |u, cx| u.install(true, cx));
    assert_eq!(b.doing(cx), Doing::Ready);
    // A clip is on its way, however long that takes.
    b.wait(cx, 3);
    assert_eq!(b.left.get(), 0);
    // An open popup and a recent copy are no reason to wait, for who has asked.
    b.moment.set(Moment {
        popup_shown: true,
        last_copy_ms: Some(NOW),
        ..Default::default()
    });
    cx.executor().advance_clock(SOON);
    cx.run_until_parked();
    assert_eq!(b.left.get(), 1);
    let system = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let steps = ["update.json", &system, "prepare 99.0.0", "hand over"];
    assert_eq!(b.world.done(), steps);
    // Whoever puts it in place learns from this whether it runs.
    let state = b.profile.path().join("updates.json");
    b.updater.update(cx, |u, _| u.quits());
    assert!(!clippond_update::is_settled(&state));
}

#[gpui::test]
fn a_device_that_always_sends_puts_off_no_update(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    for asked in [true, false] {
        let b = bench(World::new(), cx);
        b.moment.set(Moment {
            busy: true,
            ..Default::default()
        });
        b.act(cx, |u, cx| u.allow(true, cx));
        b.act(cx, |u, cx| {
            u.set_by_itself(!asked, cx);
            u.install(asked, cx);
        });
        b.wait(cx, 8);
        assert_eq!(b.left.get(), 0, "a clip gets the time it needs");
        b.wait(cx, 3);
        assert_eq!(b.left.get(), 1);
    }
}

#[gpui::test]
fn a_file_that_was_changed_goes_nowhere(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let b = bench(World::new(), cx);
    b.world.answers.lock().unwrap()[1] = b"neW".into();
    b.act(cx, |u, cx| u.look(true, cx));
    b.act(cx, |u, cx| u.install(true, cx));
    assert_eq!(b.doing(cx), Doing::Failed(Trouble::NotOurs));
    assert!(!b.world.done().iter().any(|d| d.starts_with("prepare")));
    assert!(!b.profile.path().join("update").exists());
    // It is still offered, for another try. The words go with the popup.
    b.act(cx, |u, cx| u.popup_shown(false, cx));
    assert_eq!(b.doing(cx), Doing::Nothing);
    assert!(b.state(cx).offer.is_some());
}

#[gpui::test]
fn trouble_is_for_those_who_asked(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let b = bench(World::new(), cx);
    b.world.offline.store(true, Relaxed);
    b.act(cx, |u, cx| u.allow(true, cx));
    assert_eq!(b.doing(cx), Doing::Nothing);
    b.act(cx, |u, cx| u.look(true, cx));
    assert_eq!(b.doing(cx), Doing::Looked(Err(Trouble::Offline)));
    b.world.offline.store(false, Relaxed);
    b.world.answers.lock().unwrap()[0] = b"<html>".into();
    b.act(cx, |u, cx| u.look(true, cx));
    assert_eq!(b.doing(cx), Doing::Looked(Err(Trouble::NotOurs)));
    assert_eq!(b.state(cx).checked_ms, None);
}

#[gpui::test]
fn by_itself_it_disturbs_nobody(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let b = bench(World::new(), cx);
    b.moment.set(Moment {
        last_copy_ms: Some(NOW),
        ..Default::default()
    });
    b.act(cx, |u, cx| u.allow(true, cx));
    b.until(cx, |d| d == Doing::Ready);
    b.wait(cx, 4);
    assert_eq!(b.left.get(), 0);
    b.wait(cx, 2);
    assert_eq!(b.left.get(), 1);
}

#[gpui::test]
fn what_failed_before_waits_for_a_press(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let b = bench(World::new(), cx);
    b.updater
        .update(cx, |u, cx| u.skip(NEW.parse().unwrap(), cx));
    b.act(cx, |u, cx| u.look(true, cx));
    b.act(cx, |u, cx| u.popup_shown(false, cx));
    b.wait(cx, 3);
    assert_eq!(b.world.done(), ["update.json"]);
    b.act(cx, |u, cx| u.install(true, cx));
    b.wait(cx, 1);
    assert_eq!(b.left.get(), 1);
}

#[gpui::test]
fn what_check_now_finds_comes_by_itself_too(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let b = bench(World::new(), cx);
    // The daily look is over, and brought nothing.
    b.world.can_install.store(false, Relaxed);
    b.act(cx, |u, cx| u.allow(true, cx));
    b.world.can_install.store(true, Relaxed);
    b.act(cx, |u, cx| u.look(true, cx));
    assert_eq!(b.doing(cx), Doing::Looked(Ok(Found::Newer)));
    b.act(cx, |u, cx| u.popup_shown(false, cx));
    b.wait(cx, 1);
    assert_eq!(b.left.get(), 1);
}

#[gpui::test]
fn a_press_counts_while_it_looks(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let b = bench(World::new(), cx);
    b.act(cx, |u, cx| u.look(true, cx));
    b.moment.set(Moment {
        busy: true,
        ..Default::default()
    });
    let slow = b.world.slow.lock().unwrap();
    b.updater.update(cx, |u, cx| {
        u.allow(true, cx);
        assert_eq!(u.doing(), Doing::Looking);
        u.install(true, cx);
        // Pressed twice.
        u.install(true, cx);
    });
    b.until(cx, |d| d == Doing::Ready);
    b.world.done();
    drop(slow);
    // The answer comes late, and changes nothing about that.
    std::thread::sleep(Duration::from_millis(50));
    cx.run_until_parked();
    assert_eq!(b.doing(cx), Doing::Ready);
    b.moment.take();
    cx.executor().advance_clock(SOON);
    cx.run_until_parked();
    assert_eq!(
        (b.left.get(), b.world.done()),
        (1, vec!["hand over".into()])
    );
}

#[gpui::test]
fn who_switches_it_off_gets_none_that_waits(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let off: [fn(&mut Updater, &mut Context<Updater>); 2] = [
        |u, cx| u.set_by_itself(false, cx),
        |u, cx| u.allow(false, cx),
    ];
    for off in off {
        let b = bench(World::new(), cx);
        b.moment.set(Moment {
            popup_shown: true,
            ..Default::default()
        });
        b.act(cx, |u, cx| u.allow(true, cx));
        b.until(cx, |d| d == Doing::Ready);
        b.act(cx, off);
        assert_eq!(b.doing(cx), Doing::Nothing);
        assert!(!b.profile.path().join("update").exists());
        b.moment.take();
        b.wait(cx, 2);
        assert_eq!(b.left.get(), 0);
    }
}

#[gpui::test]
fn who_switches_it_off_ends_the_download(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let b = bench(World::new(), cx);
    let halfway = b.world.halfway.lock().unwrap();
    b.updater.update(cx, |u, cx| u.allow(true, cx));
    b.until(cx, |d| d == Doing::Fetching(33));
    b.updater.update(cx, |u, cx| u.set_by_itself(false, cx));
    drop(halfway);
    b.until(cx, |d| d == Doing::Nothing);
    assert!(!b.profile.path().join("update").exists());
    assert!(!b.world.done().iter().any(|d| d.starts_with("prepare")));
    // Whoever changes their mind gets it after all.
    b.act(cx, |u, cx| u.set_by_itself(true, cx));
    b.wait(cx, 1);
    assert_eq!(b.left.get(), 1);
}

#[gpui::test]
fn what_an_update_left_behind_goes(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let b = bench(World::new(), cx);
    let folder = b.profile.path().join("update");
    fs::create_dir_all(folder.join("new")).unwrap();
    b.wait(cx, 1);
    assert!(!folder.exists());
    // But never while the next one is in there.
    let b = bench(World::new(), cx);
    b.moment.set(Moment {
        busy: true,
        ..Default::default()
    });
    b.act(cx, |u, cx| u.look(true, cx));
    b.act(cx, |u, cx| u.install(true, cx));
    b.wait(cx, 1);
    assert!(b.profile.path().join("update").exists());
}

#[gpui::test]
fn who_becomes_impatient_does_not_get_two_of_them(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let b = bench(World::new(), cx);
    b.world.was_replaced.store(true, Relaxed);
    let busy = Moment {
        busy: true,
        ..Default::default()
    };
    b.moment.set(busy);
    // A package manager was here.
    b.wait(cx, 1);
    assert_eq!(b.doing(cx), Doing::Ready);
    assert!(cx.read(|cx| b.updater.read(cx).needs_restart()));
    b.act(cx, |u, cx| u.restart(cx));
    b.act(cx, |u, cx| u.restart(cx));
    b.moment.take();
    b.wait(cx, 2);
    assert_eq!(
        (b.left.get(), b.world.done()),
        (1, vec!["hand over".into()])
    );
    let state = b.profile.path().join("updates.json");
    assert!(clippond_update::is_settled(&state));
}
