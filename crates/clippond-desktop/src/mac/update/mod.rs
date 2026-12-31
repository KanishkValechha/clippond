//! Puts a new version in place of this one.
//!
//! The app unpacks and checks it beside its profile. The last step can't be done by
//! an app that has to end for it, so that is for [`last_step`], the old program once
//! more as a process of its own.

mod last_step;

pub use last_step::last_step;

use crate::updates::{Outside, Trouble, version_of};
use clippond_update::Version;
use objc2_foundation::NSProcessInfo;
use std::{
    ffi::OsStr,
    fs,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
};

pub struct RealOutside;

impl Outside for RealOutside {
    fn can_install(&self, folder: &Path) -> bool {
        // It takes a moment, and doesn't change while we run.
        static CAN: OnceLock<bool> = OnceLock::new();
        *CAN.get_or_init(|| {
            this_app().is_some_and(|app| {
                is_replaceable(&app) && share_a_volume(&app, folder) && requirement(&app).is_some()
            })
        })
    }

    fn comes_with_system(&self) -> bool {
        false
    }

    /// If the user puts another version there by hand, Finder asks them to quit this
    /// one first.
    fn was_replaced(&self) -> bool {
        false
    }

    fn prepare(&self, file: &Path, version: Version, folder: &Path) -> Result<(), Trouble> {
        let app = this_app().ok_or(Trouble::Refused)?;
        let requirement = requirement(&app).ok_or(Trouble::Refused)?;
        let new = new_app(folder);
        let into = new.parent().ok_or(Trouble::Refused)?;
        if !works(
            tool("/usr/bin/ditto")
                .args(["-x", "-k"])
                .arg(file)
                .arg(into),
        ) {
            return Err(Trouble::Disk);
        }
        if !meets(&new, &requirement) {
            return Err(Trouble::NotOurs);
        }
        if version_of(&program_in(&new)?) != Some(version) {
            return Err(Trouble::Broken);
        }
        Ok(())
    }

    fn hand_over(&self, folder: &Path) -> Result<(), Trouble> {
        last_step::start(folder).map_err(|_| Trouble::Refused)
    }
}

pub fn system_version() -> Version {
    let v = NSProcessInfo::processInfo().operatingSystemVersion();
    let text = format!("{}.{}.{}", v.majorVersion, v.minorVersion, v.patchVersion);
    text.parse().unwrap_or_default()
}

/// The bundle that this program is in.
fn this_app() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let app = program.ancestors().nth(3)?;
    (app.extension() == Some(OsStr::new("app"))).then(|| app.into())
}

/// Where the program of this name is in a bundle.
fn program_in(app: &Path) -> Result<PathBuf, Trouble> {
    let me = std::env::current_exe().map_err(|_| Trouble::Refused)?;
    let name = me.file_name().ok_or(Trouble::Refused)?;
    Ok(app.join("Contents/MacOS").join(name))
}

/// Where the new version waits, and then the old one. It has the name that
/// `scripts/bundle-macos.sh` packs it with. The one in use may have another, such as
/// "Clippond 2.app", and keeps that when the two change places.
fn new_app(folder: &Path) -> PathBuf {
    folder.join("new/Clippond.app")
}

fn is_replaceable(app: &Path) -> bool {
    // macOS runs an app that was never moved from a place that it makes up. And one
    // on a disk image can't be changed.
    let made_up = app
        .components()
        .any(|c| c.as_os_str() == "AppTranslocation");
    let folder = app.parent().unwrap_or(app);
    !made_up && is_writable(app) && is_writable(folder)
}

/// The two versions change places in one step, which works only on one volume. The
/// folder comes and goes, but the profile around it stays.
fn share_a_volume(app: &Path, folder: &Path) -> bool {
    let volume = |of: &Path| fs::metadata(of).map(|m| m.dev()).ok();
    let there = folder.parent().and_then(volume);
    there.is_some() && there == volume(app)
}

fn is_writable(path: &Path) -> bool {
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: it reads the path, which ends with a zero.
    unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
}

/// What macOS knows this app by. None if that is this one build, because no other
/// could ever meet it. So it is for one that was built by hand.
fn requirement(app: &Path) -> Option<String> {
    let mut asked = tool("/usr/bin/codesign");
    let said = asked.args(["--display", "-r-"]).arg(app).output().ok()?;
    lasting(&String::from_utf8(said.stdout).ok()?)
}

/// Whether an app is whole and is the same one for macOS. Whatever that allowed this
/// one, it allows the other.
fn meets(app: &Path, requirement: &str) -> bool {
    works(
        tool("/usr/bin/codesign")
            .args(["--verify", "--strict", "--deep"])
            .arg(format!("-R={requirement}"))
            .arg(app),
    )
}

fn lasting(said: &str) -> Option<String> {
    let mut lines = said.lines();
    let requirement = lines.find_map(|l| l.trim_start_matches("# ").strip_prefix("designated => "));
    requirement
        .filter(|r| r.contains("certificate") && !r.contains("cdhash"))
        .map(Into::into)
}

fn tool(path: &str) -> Command {
    let mut tool = Command::new(path);
    tool.stdin(Stdio::null()).stderr(Stdio::null());
    tool
}

fn works(command: &mut Command) -> bool {
    let done = command.stdout(Stdio::null()).status();
    done.is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_lasting_identity_can_be_replaced() {
        let signed = "designated => identifier \"app.clippond\" and certificate leaf = H\"ab\"\n";
        let wanted = "identifier \"app.clippond\" and certificate leaf = H\"ab\"";
        assert_eq!(lasting(signed).as_deref(), Some(wanted));
        assert_eq!(lasting(&format!("# {signed}")).as_deref(), Some(wanted));
        assert_eq!(lasting("# designated => cdhash H\"ab\""), None);
        assert_eq!(lasting(""), None);
    }

    #[test]
    fn only_on_the_volume_of_the_profile() {
        let folder = tempfile::tempdir().unwrap();
        let update = folder.path().join("update");
        assert!(share_a_volume(folder.path(), &update));
        assert!(!share_a_volume("/dev".as_ref(), &update));
        assert!(!share_a_volume(&folder.path().join("nothing"), &update));
    }

    #[test]
    fn only_where_it_stays_and_may_be_changed() {
        let folder = tempfile::tempdir().unwrap();
        let app = folder.path().join("Clippond.app");
        assert!(!is_replaceable(&app));
        fs::create_dir(&app).unwrap();
        assert!(is_replaceable(&app));
        let moved = folder.path().join("AppTranslocation/x/d/Clippond.app");
        fs::create_dir_all(&moved).unwrap();
        assert!(!is_replaceable(&moved));
        assert!(!is_replaceable("/System/Applications/Notes.app".as_ref()));
        // A test is in no bundle.
        assert!(!RealOutside.can_install(&folder.path().join("update")));
    }
}
