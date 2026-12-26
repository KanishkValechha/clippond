//! Which Wayland display to use, and the guard that keeps tests away from the
//! one in front of the user.

use std::{
    env, io,
    os::unix::{fs::MetadataExt, net::UnixStream},
    path::{Path, PathBuf},
};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Display {
    /// The one the user copies to.
    User,
    /// A private one, for tests, by the full path of its socket.
    Private(PathBuf),
}

impl Display {
    /// Doesn't wait for the desktop to say anything. Fails with `InvalidInput` if
    /// a display that should be private is not.
    pub fn connect(&self) -> io::Result<UnixStream> {
        match self {
            Self::User => {
                let socket = users_socket();
                UnixStream::connect(socket.ok_or(io::ErrorKind::NotFound)?)
            }
            Self::Private(socket) => UnixStream::connect(private(socket)?),
        }
    }
}

/// Where the socket really is, if it may be used in a test.
fn private(socket: &Path) -> io::Result<PathBuf> {
    let refuse = |why: &str| Err(io::Error::new(io::ErrorKind::InvalidInput, why));
    if !socket.is_absolute() {
        return refuse("a private display is named by the full path of its socket");
    }
    // Links could lead anywhere.
    let Ok(socket) = socket.canonicalize() else {
        return refuse("there is no such display");
    };
    if !in_private_desktop() && is_the_users(&socket, &users_folders(), users_socket()) {
        return refuse("that display is not private");
    }
    Ok(socket)
}

/// The display that ordinary programs would open here. Nothing else in Clippond
/// asks for it, and `tests/real_clipboard.rs` checks that.
fn users_socket() -> Option<PathBuf> {
    let set = |name| env::var_os(name).filter(|v| !v.is_empty());
    let name = PathBuf::from(set("WAYLAND_DISPLAY").unwrap_or_else(|| "wayland-0".into()));
    if name.is_absolute() {
        return Some(name);
    }
    Some(Path::new(&set("XDG_RUNTIME_DIR")?).join(name))
}

/// Where the sockets of the user's session are, also for a program that was
/// started without the variables that lead there.
fn users_folders() -> Vec<PathBuf> {
    let me = rustix::process::getuid().as_raw();
    let by_name = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let all = [Some(format!("/run/user/{me}").into()), by_name];
    all.into_iter()
        .flatten()
        .filter_map(|p| p.canonicalize().ok())
        .collect()
}

/// Whether a socket is in one of these folders, or is this one by another name.
fn is_the_users(socket: &Path, folders: &[PathBuf], theirs: Option<PathBuf>) -> bool {
    let identity = |p: &Path| p.metadata().ok().map(|m| (m.dev(), m.ino()));
    folders.iter().any(|f| socket.starts_with(f))
        || theirs.is_some_and(|t| identity(&t).is_some_and(|t| identity(socket) == Some(t)))
}

/// Whether this runs under `scripts/private-desktop.sh`, where nothing leads to
/// the user's session. The variable alone could have been left over in a shell,
/// but in there `bwrap` is also the first of all processes.
pub(crate) fn in_private_desktop() -> bool {
    env::var_os("CLIPPOND_PRIVATE_DESKTOP").is_some_and(|v| v == "inside")
        && std::fs::read("/proc/1/comm").is_ok_and(|name| name == b"bwrap\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_users_display_is_never_private() {
        let root = env::temp_dir().join(format!("clippond-display-{}", std::process::id()));
        let [theirs, other] = ["theirs", "other"].map(|n| root.join(n));
        for folder in [&theirs, &other] {
            std::fs::create_dir_all(folder).unwrap();
        }
        // Any file will do, and the path of a socket may not be this long.
        for folder in [&theirs, &other] {
            std::fs::write(folder.join("w"), "").unwrap();
        }
        let theirs = theirs.canonicalize().unwrap();
        let folders = [theirs.clone()];
        let elsewhere = other.canonicalize().unwrap().join("w");

        assert!(is_the_users(&theirs.join("w"), &folders, None));
        assert!(!is_the_users(&elsewhere, &folders, None));
        assert!(is_the_users(&elsewhere, &[], Some(elsewhere.clone())));
        // The same socket under a second name.
        let second = other.join("second");
        std::fs::hard_link(&elsewhere, &second).unwrap();
        assert!(is_the_users(&second, &folders, Some(elsewhere)));
        assert!(!is_the_users(&second, &folders, Some(theirs.join("w"))));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_private_display_needs_a_full_path_and_a_socket() {
        for no in ["", "wayland-1", "./wayland-1", "/nowhere/wayland-1"] {
            let refused = Display::Private(no.into()).connect().unwrap_err();
            assert_eq!(refused.kind(), io::ErrorKind::InvalidInput, "{no}");
        }
    }
}
