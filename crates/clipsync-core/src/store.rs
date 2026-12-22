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
mod tests {
    use super::*;
    use crate::{identity::Identity, members::Members};

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("profile")).unwrap();
        (dir, store)
    }

    #[test]
    fn a_missing_file_gives_the_default_and_a_damaged_one_a_pause() {
        let (_dir, s) = store();
        let load = || s.load::<Settings>("settings.json", Settings::after_damage);
        assert!(!load().unwrap().paused);
        let mine = Settings {
            paused: false,
            port: 7,
            ..Settings::default()
        };
        s.save("settings.json", &mine).unwrap();
        assert_eq!(load().unwrap(), mine);
        for damaged in ["", "{\"paused\": fal", "7", "{\"paused\": \"no\"}"] {
            fs::write(s.dir.join("settings.json"), damaged).unwrap();
            let instead = load().unwrap();
            assert!(instead.paused, "{damaged:?}");
            assert_eq!(
                fs::read(s.dir.join("settings.damaged")).unwrap(),
                damaged.as_bytes()
            );
            assert_eq!(load().unwrap(), instead, "the next start finds the same");
        }
        // It is readable, but says nothing about a pause.
        fs::write(s.dir.join("settings.json"), "{\"name\":\"x\",\"port\":7}").unwrap();
        let read = load().unwrap();
        assert_eq!(
            (read.paused, read.name.as_deref(), read.port),
            (true, Some("x"), 7)
        );
        let members = s.load::<Members>("devices.json", Members::default).unwrap();
        assert_eq!(members.active().count(), 0);
    }

    #[cfg(unix)]
    mod unix {
        use super::*;
        use std::os::unix::fs::{PermissionsExt, symlink};

        fn mode(p: &Path) -> u32 {
            fs::symlink_metadata(p).unwrap().permissions().mode() & 0o777
        }
        fn chmod(p: &Path, mode: u32) {
            fs::set_permissions(p, fs::Permissions::from_mode(mode)).unwrap();
        }

        #[test]
        fn a_file_that_cannot_be_read_is_an_error_and_is_left_alone() {
            let (_dir, s) = store();
            let load = || s.load::<Settings>("settings.json", Settings::after_damage);
            let path = s.dir.join("settings.json");
            s.save("settings.json", &Settings::default()).unwrap();
            let before = fs::read(&path).unwrap();
            chmod(&path, 0);
            // Root can read anything, and then there is nothing to test.
            if fs::read(&path).is_err() {
                assert_eq!(load().unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            }
            chmod(&path, 0o600);
            assert_eq!(fs::read(&path).unwrap(), before);
            // Another way for a read to fail.
            fs::remove_file(&path).unwrap();
            fs::create_dir(&path).unwrap();
            assert!(load().is_err());
            assert!(path.is_dir());
        }

        #[test]
        fn a_damaged_file_that_cannot_be_kept_aside_is_an_error() {
            let (_dir, s) = store();
            fs::write(s.dir.join("settings.json"), "damaged").unwrap();
            fs::create_dir(s.dir.join("settings.damaged")).unwrap();
            assert!(
                s.load::<Settings>("settings.json", Settings::after_damage)
                    .is_err()
            );
            assert_eq!(fs::read(s.dir.join("settings.json")).unwrap(), b"damaged");
        }

        #[test]
        fn only_the_user_can_read_the_profile() {
            let (_dir, s) = store();
            assert_eq!(mode(&s.dir), 0o700);
            let id = Identity::load_or_create(&s.key_path()).unwrap().id;
            s.save("settings.json", &Settings::default()).unwrap();
            assert_eq!(mode(&s.key_path()), 0o600);
            assert_eq!(mode(&s.dir.join("settings.json")), 0o600);
            // Both are put right if something has opened them up.
            chmod(&s.dir, 0o755);
            chmod(&s.key_path(), 0o644);
            Store::open(&s.dir).unwrap();
            assert_eq!(Identity::load_or_create(&s.key_path()).unwrap().id, id);
            assert_eq!((mode(&s.dir), mode(&s.key_path())), (0o700, 0o600));
        }

        #[test]
        fn a_planted_link_does_not_redirect_a_write() {
            let (dir, s) = store();
            let (path, victim) = (s.dir.join("devices.json"), dir.path().join("victim"));
            fs::write(&victim, "precious").unwrap();
            chmod(&victim, 0o644);
            symlink(
                &victim,
                path.with_extension(format!("tmp{}", std::process::id())),
            )
            .unwrap();
            symlink(&victim, &path).unwrap();
            write_private(&path, b"secret").unwrap();
            assert_eq!(fs::read(&victim).unwrap(), b"precious");
            assert!(fs::symlink_metadata(&path).unwrap().is_file());
            assert_eq!(
                (fs::read(&path).unwrap(), mode(&path)),
                (b"secret".to_vec(), 0o600)
            );
            // Nothing is left lying about.
            assert_eq!(fs::read_dir(&s.dir).unwrap().count(), 1);
        }
    }
}
