//! Files in a profile folder: the device key, paired devices and settings.
//! Clip content is never written here.

use crate::lock;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::HashMap,
    fs, io,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// None uses the computer's own name.
    pub name: Option<String>,
    /// We always write it. If it isn't there, somebody else had a hand in the
    /// file, and the user may have paused.
    #[serde(default = "nobody_knows")]
    pub paused: bool,
    /// Random name used on mDNS, so adverts say nothing about the owner.
    pub discovery_id: String,
    /// The port last used, kept so saved addresses stay right.
    pub port: u16,
}

impl Settings {
    /// For when the file can't be understood. The user may have paused, so
    /// nothing is shared until they say so.
    pub fn after_damage() -> Self {
        Self {
            paused: true,
            ..Self::default()
        }
    }
}

fn nobody_knows() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        let mut id = [0; 10];
        getrandom::fill(&mut id).expect("the system has randomness");
        Self {
            name: None,
            paused: false,
            discovery_id: data_encoding::BASE32_NOPAD.encode(&id).to_lowercase(),
            port: 0,
        }
    }
}

#[derive(Clone)]
pub struct Store {
    pub dir: PathBuf,
    /// What we last wrote to each file. Writing waits for the disk, so there is
    /// no point in writing the same again.
    written: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

impl Store {
    pub fn open(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        Ok(Self {
            dir: dir.to_path_buf(),
            written: Arc::default(),
        })
    }

    pub fn key_path(&self) -> PathBuf {
        self.dir.join("device.key")
    }

    /// A missing file gives the default. For a damaged one, a copy is kept aside
    /// and `damaged` takes its place, on the disk as well. At no moment is the
    /// file missing, or the next start would take that for the first one. Any
    /// other failure is an error, because saving later would destroy a file
    /// that may be fine.
    pub fn load<T: Serialize + DeserializeOwned + Default>(
        &self,
        name: &str,
        damaged: fn() -> T,
    ) -> io::Result<T> {
        let p = self.dir.join(name);
        let bytes = match fs::read(&p) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
            Err(e) => return Err(e),
        };
        if let Ok(v) = serde_json::from_slice(&bytes) {
            return Ok(v);
        }
        write_private(&p.with_extension("damaged"), &bytes)?;
        let instead = damaged();
        write_private(&p, &serde_json::to_vec_pretty(&instead)?)?;
        Ok(instead)
    }

    pub fn save<T: Serialize>(&self, name: &str, v: &T) -> io::Result<()> {
        self.write(name, v, true)
    }

    /// Survives a crash of ours, but perhaps not one of the computer.
    pub fn save_unsynced<T: Serialize>(&self, name: &str, v: &T) -> io::Result<()> {
        self.write(name, v, false)
    }

    fn write<T: Serialize>(&self, name: &str, v: &T, sync: bool) -> io::Result<()> {
        let (path, data) = (self.dir.join(name), serde_json::to_vec_pretty(v)?);
        let mut written = lock(&self.written);
        if written.get(name) == Some(&data) && path.exists() {
            return Ok(());
        }
        write_whole(&path, &data, sync)?;
        written.insert(name.into(), data);
        Ok(())
    }
}

/// Writes a whole file or nothing, readable only by the user.
pub fn write_private(path: &Path, data: &[u8]) -> io::Result<()> {
    write_whole(path, data, true)
}

fn write_whole(path: &Path, data: &[u8], sync: bool) -> io::Result<()> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let mut o = fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(&tmp)?;
    f.write_all(data)?;
    if sync {
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

pub fn restrict(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
