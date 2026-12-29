//! Updates on Linux. A package belongs to the package manager, so the app never
//! replaces itself. It only starts again once that has been done.

use super::process;
use crate::{
    options, quitting,
    updates::{Outside, Trouble, version_of},
};
use clippond_update::Version;
use std::{
    ffi::OsString,
    fs, io,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
};

const PACKAGED: &str = "/usr/bin/clippond-desktop";
const PACMAN: &str = "/etc/pacman.conf";
/// There while pacman works. Until then not everything of an update may be there.
const PACMAN_WORKS: &str = "/var/lib/pacman/db.lck";

pub struct RealOutside;

impl Outside for RealOutside {
    fn can_install(&self, _: &Path) -> bool {
        false
    }

    fn comes_with_system(&self) -> bool {
        let packaged = program().is_ok_and(|p| p == Path::new(PACKAGED));
        packaged && fs::read_to_string(PACMAN).is_ok_and(|config| has_our_packages(&config))
    }

    fn was_replaced(&self) -> bool {
        let was = std::env::current_exe().is_ok_and(|p| replacement(&p).is_some());
        was && !Path::new(PACMAN_WORKS).exists()
    }

    fn prepare(&self, _: &Path, _: Version, _: &Path) -> Result<(), Trouble> {
        Err(Trouble::Refused)
    }

    /// The new program takes over this very process, so whatever started us goes on
    /// looking after it.
    fn hand_over(&self, _: &Path) -> Result<(), Trouble> {
        let new = program().map_err(|_| Trouble::Broken)?;
        // One that lacks a library would leave the user with nothing.
        version_of(&new).ok_or(Trouble::Broken)?;
        quitting::then(move || {
            let args: Vec<OsString> = options::for_a_restart(std::env::args_os().skip(1));
            for program in [new, "/proc/self/exe".into()] {
                // Comes back only if it fails.
                let _ = process::for_the_user(&program).args(&args).exec();
            }
        });
        Ok(())
    }
}

/// Our packages say themselves what they need.
pub fn system_version() -> Version {
    Version::default()
}

/// Whether pacman knows the place that our packages come from.
fn has_our_packages(config: &str) -> bool {
    config.lines().any(|line| line.trim() == "[clippond]")
}

/// This program. If it has been replaced, that is the new one.
pub(super) fn program() -> io::Result<PathBuf> {
    let path = std::env::current_exe()?;
    Ok(replacement(&path).unwrap_or(path))
}

/// What is now where this program was. Linux adds a word to the path of one that
/// has gone.
fn replacement(path: &Path) -> Option<PathBuf> {
    let new = PathBuf::from(path.to_str()?.strip_suffix(" (deleted)")?);
    (!path.exists() && new.is_file()).then_some(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_that_it_was_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let (app, gone) = ("clippond-desktop", "clippond-desktop (deleted)");
        let [app, gone] = [app, gone].map(|name| folder.path().join(name));
        // Removed, and nothing in its place.
        assert_eq!(replacement(&gone), None);
        fs::write(&app, "").unwrap();
        assert_eq!(replacement(&app), None);
        assert_eq!(replacement(&gone), Some(app));
        // Somebody calls their program that.
        fs::write(&gone, "").unwrap();
        assert_eq!(replacement(&gone), None);
        assert!(!RealOutside.was_replaced());
    }

    #[test]
    fn promises_a_system_update_only_where_there_is_one() {
        assert!(has_our_packages(
            "[core]\nInclude = x\n\n[clippond]\nServer = y"
        ));
        assert!(!has_our_packages("[core]\n#[clippond]\n"));
        // This is a test and not in /usr/bin.
        assert!(!RealOutside.comes_with_system());
    }
}
