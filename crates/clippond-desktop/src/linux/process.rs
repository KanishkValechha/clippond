//! Before anything else starts: whether this desktop will do, and which graphics
//! card to leave alone.

use super::desktop::Desktop;
use crate::options::{ClipboardChoice, Options};
use std::{
    collections::HashMap,
    ffi::OsStr,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use zbus::Variant;

/// How to end one that no longer answers.
pub const QUIT_THE_OTHER: &str =
    "End the program clippond-desktop in your system monitor, then open Clippond again.";

const NO_WAYLAND: &str = "It needs a Wayland desktop, and works on Hyprland and Sway. \
                          X11 isn't supported yet.";
const NOT_THIS_DESKTOP: &str = "This desktop lacks what Clippond needs to watch the clipboard \
                                and to show its popup. Clippond works on Hyprland and Sway. \
                                GNOME isn't supported yet.";
/// Switches off the drivers of graphics cards that it names.
const NO_DRIVER: &str = "VK_LOADER_DRIVERS_DISABLE";
/// Whether that was done here, and not by the user.
static NVIDIA_IS_OFF: AtomicBool = AtomicBool::new(false);
/// How long a desktop may take to show a message that also goes to the terminal.
const NOTICE_LIMIT: Duration = Duration::from_secs(1);

/// Fails if Clippond can't work here. The user hears of that too, as the reason
/// goes to a terminal that may not be there.
pub fn prepare(o: &Options) -> Result<(), String> {
    give_back_images();
    if !o.window {
        return Ok(());
    }
    let desktop = Desktop::look();
    if let Some(why) = why_not(desktop.as_ref(), &o.clipboard) {
        if o.clipboard == ClipboardChoice::Real {
            let _ = zbus::block_on(notify(why));
        }
        return Err(format!("Clippond can't start. {why}"));
    }
    if desktop.is_some_and(|d| d.avoids_nvidia) {
        leave_nvidia_asleep();
    }
    Ok(())
}

/// The allocator would keep blocks of the size of an image for later, up to 60 MB
/// after a few of them. Above this size it now gives them back at once.
fn give_back_images() {
    // SAFETY: called at the start of `main`, while there is no other thread.
    unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, 1 << 20) };
}

fn why_not(desktop: Option<&Desktop>, clipboard: &ClipboardChoice) -> Option<&'static str> {
    match desktop {
        None => Some(NO_WAYLAND),
        Some(d) if !d.has_layers => Some(NOT_THIS_DESKTOP),
        Some(d) if !d.shares_clipboard && *clipboard == ClipboardChoice::Real => {
            Some(NOT_THIS_DESKTOP)
        }
        Some(_) => None,
    }
}

/// Looking for a graphics card loads the driver of every one there is. NVIDIA's
/// takes a fifth of a second and 25 MB, and wakes a card that laptops keep off to
/// save the battery. The desktop has shown that another one will do.
fn leave_nvidia_asleep() {
    if std::env::var_os(NO_DRIVER).is_none() {
        // SAFETY: called at the start of `main`, while there is no other thread.
        unsafe { std::env::set_var(NO_DRIVER, "*nvidia*") };
        NVIDIA_IS_OFF.store(true, Ordering::Relaxed);
    }
}

/// To start another program for the user, or this one again. It may well want the
/// card that this one leaves alone.
pub(super) fn for_the_user(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    if NVIDIA_IS_OFF.load(Ordering::Relaxed) {
        command.env_remove(NO_DRIVER);
    }
    command
}

async fn notify(why: &str) -> zbus::Result<()> {
    let bus = zbus::connection::Builder::session();
    let bus = bus.method_timeout(NOTICE_LIMIT).build().await?;
    let nothing: (&[&str], HashMap<&str, Variant<'_>>) = (&[], HashMap::new());
    let message = (
        "Clippond",
        0u32,
        super::APP_ID,
        "Clippond can't start",
        why,
        nothing.0,
        nothing.1,
        -1i32,
    );
    bus.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &message,
    )
    .await?;
    Ok(())
}

/// Linux has no name for this that a program may use without asking.
pub fn hurry_this_thread() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_so_where_it_cannot_work() {
        let desktop = |has_layers, shares_clipboard| Desktop {
            has_layers,
            shares_clipboard,
            avoids_nvidia: false,
        };
        let (real, fake) = (ClipboardChoice::Real, ClipboardChoice::Fake);
        assert_eq!(why_not(Some(&desktop(true, true)), &real), None);
        assert_eq!(why_not(None, &real), Some(NO_WAYLAND));
        let gnome = desktop(false, false);
        assert_eq!(why_not(Some(&gnome), &real), Some(NOT_THIS_DESKTOP));
        let half = desktop(true, false);
        assert_eq!(why_not(Some(&half), &real), Some(NOT_THIS_DESKTOP));
        assert_eq!(why_not(Some(&half), &fake), None);
    }

    #[test]
    fn other_apps_may_use_every_card() {
        let changes = || {
            let command = for_the_user("true");
            command
                .get_envs()
                .map(|(n, v)| (n == NO_DRIVER, v.is_none()))
                .collect::<Vec<_>>()
        };
        // What the user has set stays.
        assert_eq!(changes(), []);
        NVIDIA_IS_OFF.store(true, Ordering::Relaxed);
        assert_eq!(changes(), [(true, true)]);
    }
}
