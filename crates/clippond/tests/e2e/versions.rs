//! Next to another version, and what is left after an update.

use crate::{lab::*, report::Report};
use clippond_core::control::{About, Fake, Reply, Request};
use std::time::Instant;

/// Devices are never all updated at once.
pub fn next_to_another_one(r: &mut Report) {
    let Some(other) = other_version() else {
        r.skipped("CLIPPOND_OTHER_VERSION isn't set");
        return;
    };
    let old = Setup::new("old").run_by(other).start();
    let version = version_of(&old);
    let new = Daemon::start("new");
    // Either may be the one that shows the code.
    let newer = Daemon::start("newer");
    pair(&old, &new);
    pair(&newer, &old);
    meet(&[&old, &new, &newer]);
    r.passed(format!("pairs with {version}, both ways"));

    for (from, to) in [(&old, [&new, &newer]), (&new, [&old, &newer])] {
        let clips = [
            Fake::CopyText(format!("from {}", from.name)),
            Fake::CopyNoise {
                png: true,
                bytes: 3_000_000,
                seed: 7,
            },
        ];
        for clip in clips {
            let clip = from.copy(clip);
            for device in to {
                device.receives(&clip, secs(5));
            }
        }
    }
    r.passed(format!("text and images go to {version} and back"));

    let old = old.kill();
    let new = new.kill();
    let (old, new) = (old.start(), new.start());
    meet(&[&old, &new]);
    let clip = old.copy_text("after a restart");
    new.receives(&clip, secs(5));
    r.passed("and still do after both have started again");
}

/// The app on Linux is told nothing. It has to notice, wait for a good moment and start again.
#[cfg(target_os = "linux")]
pub fn the_next_one_takes_over(r: &mut Report) {
    let Some(next) = next_version() else {
        r.skipped("this is for scripts/test-update.sh");
        return;
    };
    let dir = folder("app");
    std::fs::create_dir(&dir).unwrap();
    let program = dir.join("clippond-desktop");
    std::fs::copy(daemon_program(), &program).unwrap();
    let app = Setup::new("app").run_by(program.clone()).start();
    let other = Daemon::start("other");
    pair(&app, &other);
    // Its first popup would be in the way.
    let mut app = app.kill();
    app.more.push("--at-login".into());
    let app = app.start();
    meet(&[&app, &other]);
    let before = version_of(&app);

    // As pacman does it: a new file takes the name of the old one.
    let new = dir.join("new");
    std::fs::copy(next, &new).unwrap();
    std::fs::rename(&new, &program).unwrap();
    let start = Instant::now();
    // It looks once a minute.
    let after = other.until("the new version is there", secs(75), |s| {
        let device = s.device("app").filter(|_| s.is_connected("app"))?;
        device.version.clone().filter(|v| *v != before)
    });
    r.passed(format!(
        "{after} took over from {before} and is still paired"
    ));
    r.info("time until then", start.elapsed().as_secs_f64(), "s");
    assert_eq!(version_of(&app), after, "in the same process");
    copies_go_both_ways(&app, &other);
    r.passed("and copies go both ways");
}

/// Also after another version has taken over. Who watched the app was cut off then, so
/// it is asked instead.
pub fn copies_go_both_ways(app: &Daemon, other: &Daemon) {
    let clip = other.copy_text("copied after the update");
    let start = Instant::now();
    while app.contents().digest != clip.digest {
        assert!(start.elapsed() < secs(2), "the clip doesn't arrive");
        std::thread::sleep(ms(10));
    }
    let digest = app.copy_unwatched(Fake::CopyText("and back".into()));
    other.until("a clip comes back", secs(2), |_| {
        (other.contents().digest == digest).then_some(())
    });
}

fn version_of(d: &Daemon) -> String {
    match d.ask(Request::About) {
        Reply::About(About { version, .. }) => version,
        other => panic!("{other:?}"),
    }
}
