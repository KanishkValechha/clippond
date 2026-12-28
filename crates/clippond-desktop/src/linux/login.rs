//! Open at login, as an entry in the user's autostart folder. This is the only file
//! that names the folder, and tests/clipboard.rs sees to it.

use super::{firewall, process};
use crate::{
    options::{ClipboardChoice, Options, PORT},
    system::{AtLogin, SettingsPage, System},
};
use clippond_clipboard::linux::LinuxClipboard;
use gpui::App;
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
};

const NOBODY_OPENS_IT: &str = "This desktop opens nothing at login by itself. Add \
                               “clippond-desktop --at-login” to what it starts.";
const NOT_SAVED: &str = "The entry in your autostart folder couldn't be changed.";

pub struct RealSystem {
    /// None without a home folder.
    entry: Option<PathBuf>,
    /// Whether this desktop looks into that folder, as far as anyone knows.
    looks_there: Arc<Mutex<Option<bool>>>,
}

impl RealSystem {
    /// None unless this runs with the clipboard that people use.
    pub fn new(choice: &ClipboardChoice, _: Option<Arc<LinuxClipboard>>) -> Option<Self> {
        (*choice == ClipboardChoice::Real).then(|| {
            let system = Self {
                entry: folder().map(|f| f.join(super::APP_ID.to_owned() + ".desktop")),
                looks_there: Arc::default(),
            };
            system.find_out();
            system
        })
    }

    /// The answer is there the next time that somebody looks. Waiting for it could
    /// hold up the popup.
    fn find_out(&self) {
        let looks_there = self.looks_there.clone();
        std::thread::spawn(move || {
            let answer = desktop_opens_entries();
            *looks_there.lock().unwrap() = answer;
        });
    }
}

fn folder() -> Option<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    let config = set("XDG_CONFIG_HOME").map(PathBuf::from);
    let config = config.filter(|c| c.is_absolute());
    let config = config.or_else(|| Some(PathBuf::from(set("HOME")?).join(".config")))?;
    Some(config.join("autostart"))
}

/// Large desktops do it themselves. For the others systemd may. None if that can't
/// be told right now.
fn desktop_opens_entries() -> Option<bool> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let known = ["KDE", "GNOME", "XFCE", "COSMIC", "LXQt", "MATE", "Budgie"];
    if desktop.split(':').any(|d| known.contains(&d)) {
        return Some(true);
    }
    let asked = Command::new("systemctl")
        .args(["--user", "--quiet", "is-active"])
        .arg("xdg-desktop-autostart.target")
        .stdin(Stdio::null())
        .status();
    match asked.map(|s| s.code()) {
        Ok(Some(0)) => Some(true),
        // How it says no.
        Ok(Some(3 | 4)) => Some(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Some(false),
        _ => None,
    }
}

impl System for RealSystem {
    fn at_login(&self) -> AtLogin {
        let Some(entry) = &self.entry else {
            return AtLogin::Unavailable(NOT_SAVED);
        };
        let looks_there = *self.looks_there.lock().unwrap();
        self.find_out();
        state(entry, looks_there)
    }

    fn set_at_login(&self, on: bool) -> Result<(), &'static str> {
        let entry = self.entry.as_deref().ok_or(NOT_SAVED)?;
        let done = if on {
            program().and_then(|me| write(entry, &me))
        } else {
            fs::remove_file(entry).or_else(|e| match e.kind() {
                io::ErrorKind::NotFound => Ok(()),
                _ => Err(e),
            })
        };
        done.map_err(|_| NOT_SAVED)
    }

    // There is nothing to allow first, so nothing of this comes up.
    fn open_settings(&self, _: SettingsPage) {}
    fn ask_for_clipboard(&self) {}
    fn watch_clipboard(&self, _: bool) {}

    fn firewall_lets_in(&self, port: u16) -> Option<bool> {
        if port == PORT {
            firewall::lets_us_in(Path::new(firewall::FOLDER))
        } else {
            Some(true)
        }
    }

    fn open(&self, file: &Path, _: &App) {
        let mut opener = process::for_the_user("xdg-open");
        opener.arg(file).stdin(Stdio::null());
        // It may last as long as the app that it opens.
        std::thread::spawn(move || opener.status());
    }
}

fn state(entry: &Path, looks_there: Option<bool>) -> AtLogin {
    if looks_there == Some(false) {
        AtLogin::Unavailable(NOBODY_OPENS_IT)
    } else if fs::read_to_string(entry).is_ok_and(|e| is_on(&e)) {
        AtLogin::On
    } else {
        AtLogin::Off
    }
}

/// Whether it opens this program, and not one that has moved or gone since. Tools
/// that switch such entries off leave them there and say so inside.
fn is_on(entry: &str) -> bool {
    let command = program().and_then(|me| command(&me));
    let opens_this = command.is_ok_and(|c| entry.lines().any(|line| line == c));
    opens_this
        && !entry.lines().any(|line| {
            let line = line.replace(' ', "");
            line == "Hidden=true" || line == "X-GNOME-Autostart-enabled=false"
        })
}

/// This program. After an update has replaced it, Linux adds a word to its path.
fn program() -> io::Result<PathBuf> {
    let path = std::env::current_exe()?;
    let new = path.to_str().and_then(|p| p.strip_suffix(" (deleted)"));
    Ok(match new.map(PathBuf::from) {
        Some(new) if !path.exists() => new,
        _ => path,
    })
}

fn write(entry: &Path, app: &Path) -> io::Result<()> {
    if let Some(folder) = entry.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = entry.with_extension("new");
    fs::write(&new, text(app)?)?;
    fs::rename(new, entry)
}

fn command(app: &Path) -> io::Result<String> {
    let app = app.to_str().filter(|a| !a.contains(['\n', '\r']));
    let app = app.ok_or(io::ErrorKind::InvalidFilename)?;
    Ok(format!("Exec={} --at-login", quoted(app)))
}

fn text(app: &Path) -> io::Result<String> {
    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Clippond\n\
         Comment=Copy on one device, paste on another\n\
         Icon={}\n\
         {}\n\
         Terminal=false\n",
        super::APP_ID,
        command(app)?
    ))
}

/// A path as the value of `Exec`. It is unescaped twice, first as a value and then
/// as an argument, and a percent sign stands for something else.
fn quoted(path: &str) -> String {
    let mut out = String::from("\"");
    for c in path.chars() {
        match c {
            '\\' => out.push_str("\\\\\\\\"),
            '"' | '`' | '$' => out.extend(["\\\\", c.to_string().as_str()]),
            '%' => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The entry says so, and nobody else does.
pub fn launched_at_login(o: &Options) -> bool {
    o.at_login
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_goes_on_and_off() {
        let home = tempfile::tempdir().unwrap();
        let system = RealSystem {
            entry: Some(home.path().join("config/autostart/x.desktop")),
            looks_there: Arc::default(),
        };
        // Without asking the desktop that the test runs on.
        let is = |system: &RealSystem| state(system.entry.as_deref().unwrap(), None);
        assert_eq!(is(&system), AtLogin::Off);
        assert_eq!(system.set_at_login(false), Ok(()));
        assert_eq!(system.set_at_login(true), Ok(()));
        assert_eq!(is(&system), AtLogin::On);
        let entry = system.entry.clone().unwrap();
        let text = fs::read_to_string(&entry).unwrap();
        assert!(text.contains("--at-login\n"), "{text}");
        // As the settings of some desktops do it.
        fs::write(&entry, text + "Hidden=true\n").unwrap();
        assert_eq!(is(&system), AtLogin::Off);
        assert_eq!(system.set_at_login(true), Ok(()));
        assert_eq!(is(&system), AtLogin::On);
        // The program was somewhere else then.
        fs::write(&entry, super::text(Path::new("/old/app")).unwrap()).unwrap();
        assert_eq!(is(&system), AtLogin::Off);
        assert_eq!(system.set_at_login(false), Ok(()));
        assert!(!entry.exists());

        let nobody = AtLogin::Unavailable(NOBODY_OPENS_IT);
        assert_eq!(state(&entry, Some(false)), nobody);
    }

    #[test]
    fn any_path_can_be_in_an_entry() {
        assert_eq!(quoted("/usr/bin/app"), "\"/usr/bin/app\"");
        assert_eq!(quoted("/a b/100%$x"), "\"/a b/100%%\\\\$x\"");
        let text = text(Path::new("/usr/bin/app")).unwrap();
        assert!(text.contains("\nExec=\"/usr/bin/app\" --at-login\n"));
        assert!(super::text(Path::new("/a\nExec=b")).is_err());
    }
}
