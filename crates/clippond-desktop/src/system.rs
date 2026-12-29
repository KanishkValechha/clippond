//! What the popup wants from the system itself. Runs with a test clipboard get a
//! pretend one, so that no test can touch what opens at login or open a window of
//! another app.

use crate::{
    options::{ClipboardChoice, Options},
    platform::login::{self, RealSystem},
};
use clippond_clipboard::{Access, SystemClipboard, fake::FakeClipboard};
use gpui::App;
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

/// Whether the app opens at login. Only the system knows, so nothing is stored.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AtLogin {
    Off,
    On,
    /// It is on, but the user has to allow it in System Settings.
    NeedsApproval,
    /// It can't be turned on, for this reason.
    Unavailable(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SettingsPage {
    LoginItems,
    LocalNetwork,
    Clipboard,
}

pub trait System {
    fn at_login(&self) -> AtLogin;
    fn set_at_login(&self, on: bool) -> Result<(), &'static str>;
    fn open_settings(&self, page: SettingsPage);
    /// Has macOS ask whether the app may read the clipboard. After that it is
    /// listed in System Settings.
    fn ask_for_clipboard(&self);
    /// Looks every second whether that was allowed.
    fn watch_clipboard(&self, on: bool);
    /// The licences of Clippond and its libraries, if they came with it.
    fn licences(&self) -> Option<PathBuf> {
        licences_near(&std::env::current_exe().ok()?)
    }
    /// Whether the firewall lets other devices in to this port. `None` if it is on and
    /// won't say. macOS asks the user by itself, so there it is never in the way.
    fn firewall_lets_in(&self, _port: u16) -> Option<bool> {
        Some(true)
    }
    /// Opens a page in the user's browser.
    fn open_page(&self, url: &str, cx: &App) {
        cx.open_url(url);
    }
    /// Opens a file in whatever app the user has for it.
    fn open(&self, file: &Path, cx: &App) {
        cx.open_with_system(file);
    }
}

/// The packages put them there. A program that was only built has none.
fn licences_near(program: &Path) -> Option<PathBuf> {
    let above = program.parent()?.parent()?;
    ["Resources", "share/licenses/clippond"]
        .map(|folder| above.join(folder).join("LICENCES.txt"))
        .into_iter()
        .find(|file| file.is_file())
}

pub fn of(
    choice: &ClipboardChoice,
    real: Option<Arc<SystemClipboard>>,
    fake: Option<FakeClipboard>,
) -> Rc<dyn System> {
    match RealSystem::new(choice, real) {
        Some(real) => Rc::new(real),
        None => Rc::new(FakeSystem::new(fake)),
    }
}

/// Does nothing and says what it was asked for. As a user would, it allows
/// whatever it is asked to.
pub struct FakeSystem {
    pub at_login: Cell<AtLogin>,
    pub refuses: Cell<Option<&'static str>>,
    pub licences: Cell<bool>,
    pub firewall_lets_in: Cell<Option<bool>>,
    asked: RefCell<Vec<String>>,
    fake: Option<FakeClipboard>,
}

impl FakeSystem {
    pub fn new(fake: Option<FakeClipboard>) -> Self {
        Self {
            at_login: Cell::new(AtLogin::Off),
            refuses: Cell::default(),
            licences: Cell::new(true),
            firewall_lets_in: Cell::new(Some(true)),
            asked: RefCell::default(),
            fake,
        }
    }
    fn note(&self, what: String) {
        self.asked.borrow_mut().push(what);
    }
    /// What it was asked for since the last time.
    #[cfg(test)]
    pub fn asked(&self) -> Vec<String> {
        self.asked.take()
    }
}

impl System for FakeSystem {
    fn at_login(&self) -> AtLogin {
        self.at_login.get()
    }
    fn set_at_login(&self, on: bool) -> Result<(), &'static str> {
        self.note(format!("at login: {on}"));
        if let Some(why) = self.refuses.get() {
            return Err(why);
        }
        self.at_login
            .set(if on { AtLogin::On } else { AtLogin::Off });
        Ok(())
    }
    fn open_settings(&self, page: SettingsPage) {
        self.note(format!("settings: {page:?}"));
        if let (SettingsPage::Clipboard, Some(fake)) = (page, &self.fake) {
            fake.set_access(Access::Allowed);
        }
    }
    fn ask_for_clipboard(&self) {
        self.note("ask for the clipboard".into());
    }
    fn watch_clipboard(&self, on: bool) {
        self.note(format!("watch the clipboard: {on}"));
    }
    fn licences(&self) -> Option<PathBuf> {
        self.licences.get().then(|| "LICENCES.txt".into())
    }
    fn firewall_lets_in(&self, _: u16) -> Option<bool> {
        self.firewall_lets_in.get()
    }
    fn open(&self, file: &Path, _: &App) {
        self.note(format!("open: {}", file.display()));
    }
    fn open_page(&self, url: &str, _: &App) {
        self.note(format!("page: {url}"));
    }
}

/// Whether the popup opens by itself when the app starts. After a login nobody
/// has asked for it.
pub fn opens_by_itself(launched_at_login: bool, no_devices: bool) -> bool {
    no_devices && !launched_at_login
}

pub fn launched_at_login(o: &Options) -> bool {
    login::launched_at_login(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_clipboard_never_gets_the_real_system() {
        for choice in [
            ClipboardChoice::Fake,
            ClipboardChoice::Private("mine".into()),
        ] {
            assert!(RealSystem::new(&choice, None).is_none(), "{choice:?}");
        }
    }

    #[test]
    fn licences_are_found_where_the_packages_put_them() {
        let root = tempfile::tempdir().unwrap();
        for (program, folder) in [
            ("usr/bin/clippond-desktop", "usr/share/licenses/clippond"),
            ("Contents/MacOS/Clippond", "Contents/Resources"),
        ] {
            let (program, folder) = (root.path().join(program), root.path().join(folder));
            assert_eq!(licences_near(&program), None);
            std::fs::create_dir_all(&folder).unwrap();
            let file = folder.join("LICENCES.txt");
            std::fs::write(&file, "MIT").unwrap();
            assert_eq!(licences_near(&program), Some(file));
        }
    }

    #[test]
    fn nothing_opens_after_a_login() {
        assert!(opens_by_itself(false, true));
        assert!(!opens_by_itself(true, true));
        assert!(!opens_by_itself(false, false) && !opens_by_itself(true, false));
    }
}
