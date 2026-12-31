//! The Mac app fetches a newer version and puts it in its own place, or stays as it
//! was. `scripts/test-update.sh` makes the versions and serves them.

use crate::{lab::*, report::Report, versions::copies_go_both_ways};
use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

const LSREGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/\
                          LaunchServices.framework/Support/lsregister";

pub fn the_app_replaces_itself(r: &mut Report) {
    let Some(offers) = next_version() else {
        r.skipped("this is for scripts/test-update.sh");
        return;
    };
    let start = Instant::now();
    let s = Scene::new(&offers, "good");
    let next = s.other.until("the new version is there", secs(75), |s| {
        let device = s.device("app").filter(|_| s.is_connected("app"))?;
        device.version.clone().filter(|v| *v == "99.0.0")
    });
    r.passed(format!("{next} took over and is still paired"));
    r.info("time until then", start.elapsed().as_secs_f64(), "s");
    assert_eq!(version_in(&s.app), next, "in its place");
    // It got here with its options, or it would have another profile.
    copies_go_both_ways(&s.device, &s.other);
    s.waits_until("it has cleaned up", |s| !s.folder().exists());
    assert_eq!(s.settings, s.read("settings.json"), "the settings");
    r.passed("and copies go both ways");
    drop(s);

    let s = Scene::new(&offers, "theirs");
    s.waits_until("it was fetched", |s| s.has_fetched());
    s.waits_until("and thrown away", |s| !s.folder().exists());
    s.is_as_before();
    r.passed("one with another certificate is refused");
    drop(s);

    let s = Scene::new(&offers, "broken");
    let skipped = "\"skipped\": \"99.0.0\"";
    s.waits_until("it was tried", |s| s.read("updates.json").contains(skipped));
    s.is_as_before();
    r.passed("one that doesn't start is taken out again");
}

/// This version runs in a place of its own, and is paired. A newer one is offered.
struct Scene {
    app: PathBuf,
    device: Daemon,
    other: Daemon,
    settings: String,
    version: String,
    /// What was asked of the server, and how much of that before we came.
    requests: (PathBuf, usize),
}

impl Scene {
    fn new(offers: &Path, offer: &str) -> Self {
        let now = offers.join("now");
        let _ = fs::remove_file(&now);
        symlink(offer, &now).unwrap();
        let requests = offers.join("requests");
        let before = fs::read(&requests).unwrap().len();

        let program = daemon_program();
        let bundle = program.ancestors().nth(3).expect("it is in a bundle");
        // Finder calls it that if there is one already. The new version comes with the
        // usual name.
        let app = folder("place").join("Clippond 2.app");
        let copied = Command::new("/usr/bin/ditto")
            .arg(bundle)
            .arg(&app)
            .status();
        assert!(copied.unwrap().success());
        let program = app.join("Contents/MacOS/Clippond");

        let device = starts_without_looking(Setup::new("app").run_by(program));
        // It is the same program, and would replace itself as well.
        let other = starts_without_looking(Setup::new("other"));
        pair(&device, &other);
        let device = device.kill();
        let wanted = r#"{"next_ms":1}"#;
        fs::write(device.dir.join("updates.json"), wanted).unwrap();
        let device = device.start();
        meet(&[&device, &other]);
        let mut me = Self {
            version: version_in(&app),
            app,
            device,
            other,
            settings: String::new(),
            requests: (requests, before),
        };
        me.settings = me.read("settings.json");
        me
    }

    /// The download is there, and the old version after the swap.
    fn folder(&self) -> PathBuf {
        self.device.dir.join("update")
    }
    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.device.dir.join(name)).unwrap_or_default()
    }
    fn has_fetched(&self) -> bool {
        let (file, before) = &self.requests;
        let asked = fs::read(file).unwrap();
        String::from_utf8_lossy(&asked[*before..]).contains(".zip")
    }

    fn waits_until(&self, what: &str, f: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !f(self) {
            assert!(start.elapsed() < secs(75), "not within 75 s: {what}");
            std::thread::sleep(ms(50));
        }
    }

    /// The old version runs, and is paired.
    fn is_as_before(&self) {
        assert_eq!(version_in(&self.app), self.version, "in its place");
        let connected = |s: &Story| {
            let device = s.device("app").filter(|_| s.is_connected("app"))?;
            (device.version.as_deref() == Some(&self.version)).then_some(())
        };
        self.other.until("it is back", secs(20), connected);
        copies_go_both_ways(&self.device, &self.other);
    }
}

fn starts_without_looking(setup: Setup) -> Daemon {
    fs::create_dir(&setup.dir).unwrap();
    // Without our lock in it, the app would take the folder for somebody else's.
    fs::write(setup.dir.join("lock"), "").unwrap();
    fs::write(setup.dir.join("updates.json"), r#"{"allowed":false}"#).unwrap();
    setup.start()
}

/// macOS started the new version, so it isn't among our processes.
impl Drop for Scene {
    fn drop(&mut self) {
        for app in [self.app.clone(), self.folder().join("new/Clippond.app")] {
            let _ = Command::new(LSREGISTER).arg("-u").arg(app).output();
        }
        let _ = Command::new("/usr/bin/pkill")
            .args(["-9", "-f"])
            .arg(self.app.parent().expect("a folder"))
            .status();
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn version_in(app: &Path) -> String {
    let program = app.join("Contents/MacOS/Clippond");
    let said = Command::new(program).arg("--version").output().unwrap();
    String::from_utf8(said.stdout).unwrap().trim().into()
}
