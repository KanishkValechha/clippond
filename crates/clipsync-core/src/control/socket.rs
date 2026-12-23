//! Where the socket is, for both sides of it.

use std::{
    fs, io,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
};

/// The system's limit for a socket's path, including the final zero.
#[cfg(target_os = "macos")]
const MAX_PATH: usize = 104;

#[cfg(not(target_os = "macos"))]
const MAX_PATH: usize = 108;

/// Where sockets go whose own folder has too long a path. Anyone may write
/// here, so they go in a folder of the user's own.
pub(super) const SHORT: &str = "/tmp";

/// The socket belongs in the profile folder. If that path is too long for the
/// system, both sides can work out the same short one.
pub(super) fn socket_path(dir: &Path, short: &Path) -> PathBuf {
    let path = dir.join("control.sock");
    if path.as_os_str().len() < MAX_PATH {
        return path;
    }
    let name = blake3::hash(dir.as_os_str().as_bytes()).to_hex();
    short
        .join(format!("clipsync-{}", me()))
        .join(format!("{}.sock", &name[..32]))
}

fn me() -> u32 {
    // SAFETY: it has no preconditions.
    unsafe { libc::getuid() }
}

/// Another user could have made the folder first, to listen in or to answer in
/// our place.
pub(super) fn check_private(folder: &Path) -> io::Result<()> {
    let m = fs::symlink_metadata(folder)?;
    if !m.is_dir() || m.uid() != me() || m.mode() & 0o077 != 0 {
        let why = format!("{} is not a private folder of yours", folder.display());
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, why));
    }
    Ok(())
}
