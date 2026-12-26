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
