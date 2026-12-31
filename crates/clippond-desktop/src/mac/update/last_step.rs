//! Swaps the two versions once the app has ended, starts the new one, and stays
//! until that has shown that it runs. If it doesn't, the old one comes back.
//!
//! This is the old program, which is known to work. The swap is one step for the
//! file system, so whatever happens, there is always a whole app in its place.

use super::{meets, new_app, program_in, requirement, this_app, tool, works};
use crate::{
    options,
    updates::{this_version, version_of},
};
use clippond_core::control::ProfileLock;
use clippond_update::{Version, is_settled, was_taken_out};
use std::{
    ffi::{CString, OsString},
    fs, io,
    os::unix::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

/// The first argument, and nothing for people.
const NAME: &str = "--last-step-of-an-update";
/// The app ends within a second.
const OLD_LIMIT: Duration = Duration::from_secs(10);
/// So long a new version may take to start on a busy Mac.
const NEW_LIMIT: Duration = Duration::from_secs(60);
/// And after this it has to be there, or it has crashed.
const APPEARS: Duration = Duration::from_secs(20);

/// Starts it, for the app that is about to end. `folder` is in the profile.
pub(super) fn start(folder: &Path) -> io::Result<()> {
    let args = options::for_a_restart(std::env::args_os().skip(1));
    Command::new(std::env::current_exe()?)
        .arg(NAME)
        .arg(folder)
        .args(args)
        .stdin(Stdio::null())
        // macOS ends what an app leaves behind in its own group.
        .process_group(0)
        .spawn()?;
    Ok(())
}

/// Does it, if that is what this process was started for.
pub fn last_step() -> bool {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|a| a != NAME) {
        return false;
    }
    // Anybody can start this with any folder. So it replaces only the app that it is
    // itself, and only by the same one in a newer version.
    if let (Some(app), Some(folder)) = (this_app(), args.next().map(PathBuf::from)) {
        let args: Vec<_> = args.collect();
        let requirement = requirement(&app);
        let version = |of: &Path| {
            let is_ours = requirement.as_ref().is_some_and(|r| meets(of, r));
            is_ours.then(|| version_of(&program_in(of).ok()?)).flatten()
        };
        replace(&app, &folder, APPEARS, version, || open(&app, &args));
    }
    true
}

/// `version` gives that of an app, if it is ours.
fn replace(
    app: &Path,
    folder: &Path,
    appears: Duration,
    version: impl Fn(&Path) -> Option<Version>,
    open: impl Fn(),
) {
    // It is deleted in the end, so it had better be the one that the app has made.
    let Some(profile) = folder.parent().filter(|_| folder.ends_with("update")) else {
        return;
    };
    let new = new_app(folder);
    let state = profile.join("updates.json");
    // While we hold it nobody can start the app in between.
    let Some(lock) = wait_until_unused(profile, OLD_LIMIT) else {
        return;
    };
    // The new version may have waited for hours, so it is checked once more. If this
    // fails, the old one starts again and says so.
    let is_newer = version(&new).is_some_and(|v| v > this_version());
    let swapped = is_newer && swap(app, &new).is_ok();
    drop(lock);
    open();
    if swapped && !runs(profile, &state, appears) {
        let lock = wait_until_unused(profile, OLD_LIMIT);
        // Somebody may have put another one there meanwhile.
        let is_this = version(&new) == Some(this_version());
        if lock.is_some() && is_this && swap(app, &new).is_ok() {
            was_taken_out(&state);
            drop(lock);
            open();
        }
    }
    let _ = fs::remove_dir_all(folder);
}

/// Whether the new version says that it runs well, or at least hasn't ended.
fn runs(profile: &Path, state: &Path, appears: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < NEW_LIMIT {
        if is_settled(state) {
            return true;
        }
        if start.elapsed() > appears && is_unused(profile) {
            return false;
        }
        sleep(Duration::from_millis(500));
    }
    !is_unused(profile)
}

fn is_unused(profile: &Path) -> bool {
    matches!(ProfileLock::take(profile), Ok(Some(_)))
}

fn wait_until_unused(profile: &Path, limit: Duration) -> Option<ProfileLock> {
    let start = Instant::now();
    while start.elapsed() < limit {
        if let Ok(Some(lock)) = ProfileLock::take(profile) {
            return Some(lock);
        }
        sleep(Duration::from_millis(20));
    }
    None
}

fn swap(a: &Path, b: &Path) -> io::Result<()> {
    let text = |p: &Path| CString::new(p.as_os_str().as_bytes());
    let (a, b) = (text(a)?, text(b)?);
    // SAFETY: it reads the two paths, which end with a zero.
    match unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// In the background, so that it takes the focus from nobody. Always as a new process:
/// one that macOS believes to be running would only be called on, without our options.
fn open(app: &Path, args: &[OsString]) {
    let mut open = tool("/usr/bin/open");
    open.args(["-g", "-n"]).arg(app).arg("--args").args(args);
    // So soon after the old one has ended, macOS may be confused about it for a moment.
    if !works(&mut open) {
        works(&mut open);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clippond_core::identity::Identity;
    use clippond_update::{News, Source, Updates, Version};
    use std::cell::RefCell;

    const NEW: &str = "99.0.0";

    struct Scene {
        root: tempfile::TempDir,
    }

    impl Scene {
        /// The old version in its place and the new one ready.
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let me = Self { root };
            // The app was there first and has made it a profile.
            drop(ProfileLock::take(&me.profile()).unwrap());
            let old = this_version().to_string();
            for (app, version) in [(me.app(), old.as_str()), (me.waiting(), NEW)] {
                fs::create_dir_all(&app).unwrap();
                fs::write(app.join("version"), version).unwrap();
            }
            me.updates(this_version()).installing(version(NEW)).unwrap();
            me
        }
        /// The user may have given it another name.
        fn app(&self) -> PathBuf {
            self.root.path().join("Clippond 2.app")
        }
        fn waiting(&self) -> PathBuf {
            new_app(&self.folder())
        }
        fn profile(&self) -> PathBuf {
            self.root.path().join("profile")
        }
        fn folder(&self) -> PathBuf {
            self.profile().join("update")
        }
        fn updates(&self, me: Version) -> Updates {
            let source = Source::new("https://example.com/", &["AAAA"]).unwrap();
            let file = self.profile().join("updates.json");
            Updates::open(file, source, me, "macos-aarch64", version("13"), 0)
        }
        fn in_place(&self) -> &'static str {
            match written(&self.app()) {
                Some(v) if v == this_version() => "old",
                Some(v) if v == version(NEW) => "new",
                _ => "another",
            }
        }
    }

    fn version(text: &str) -> Version {
        text.parse().unwrap()
    }
    fn written(app: &Path) -> Option<Version> {
        fs::read_to_string(app.join("version")).ok()?.parse().ok()
    }

    #[test]
    fn the_new_version_takes_over() {
        let s = Scene::new();
        let opened = RefCell::new(Vec::new());
        replace(&s.app(), &s.folder(), APPEARS, written, || {
            opened.borrow_mut().push(s.in_place());
            s.updates(version(NEW)).runs_well();
        });
        assert_eq!((opened.take(), s.in_place()), (vec!["new"], "new"));
        assert!(!s.folder().exists());
    }

    #[test]
    fn one_that_does_not_start_is_taken_out_again() {
        let s = Scene::new();
        let opened = RefCell::new(Vec::new());
        replace(&s.app(), &s.folder(), Duration::ZERO, written, || {
            opened.borrow_mut().push(s.in_place())
        });
        assert_eq!(opened.take(), ["new", "old"]);
        assert_eq!(s.in_place(), "old");
        let news = s.updates(this_version()).news();
        assert_eq!(news, Some(News::WouldNotStart(version(NEW))));
    }

    #[test]
    fn without_a_new_version_the_old_one_stays() {
        let s = Scene::new();
        fs::remove_dir_all(s.folder()).unwrap();
        let opened = RefCell::new(Vec::new());
        replace(&s.app(), &s.folder(), APPEARS, written, || {
            opened.borrow_mut().push(s.in_place())
        });
        assert_eq!(opened.take(), ["old"]);
        let news = s.updates(this_version()).news();
        assert_eq!(news, Some(News::NotInstalled(version(NEW))));
    }

    #[test]
    fn what_was_changed_while_it_waited_stays_out() {
        let s = Scene::new();
        let opened = RefCell::new(Vec::new());
        replace(
            &s.app(),
            &s.folder(),
            APPEARS,
            |_| None,
            || opened.borrow_mut().push(s.in_place()),
        );
        assert_eq!(opened.take(), ["old"]);
        assert!(!s.folder().exists());
    }

    #[test]
    fn an_older_version_stays_out() {
        let s = Scene::new();
        fs::write(s.waiting().join("version"), "0.0.1").unwrap();
        let opened = RefCell::new(Vec::new());
        replace(&s.app(), &s.folder(), APPEARS, written, || {
            opened.borrow_mut().push(s.in_place())
        });
        assert_eq!(opened.take(), ["old"]);
    }

    /// The new version is in place then, and stays there although it doesn't start.
    #[test]
    fn what_was_changed_during_the_trial_does_not_come_back() {
        let s = Scene::new();
        let opened = RefCell::new(Vec::new());
        replace(&s.app(), &s.folder(), Duration::ZERO, written, || {
            opened.borrow_mut().push(s.in_place());
            fs::write(s.waiting().join("version"), "0.0.1").unwrap();
        });
        assert_eq!((opened.take(), s.in_place()), (vec!["new"], "new"));
    }

    #[test]
    fn no_other_folder_is_deleted() {
        let s = Scene::new();
        let other = s.profile().join("other");
        fs::rename(s.folder(), &other).unwrap();
        // With a key in it, a profile may hold other things too.
        Identity::load_or_create(&s.profile().join("device.key")).unwrap();
        replace(&s.app(), &other, APPEARS, written, || {
            panic!("nothing to open")
        });
        assert!(other.exists());
    }

    #[test]
    fn nothing_happens_while_the_app_still_runs() {
        let s = Scene::new();
        let _app = ProfileLock::take(&s.profile()).unwrap().unwrap();
        replace(&s.app(), &s.folder(), APPEARS, written, || {
            panic!("nothing to open")
        });
        assert_eq!(s.in_place(), "old");
    }
}
