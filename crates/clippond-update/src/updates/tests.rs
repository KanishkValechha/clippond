use super::*;
use crate::testing::{Publisher, release};

const NOW: u64 = 1_800_000_000_000;
const HOUR: u64 = 3_600_000;

fn v(text: &str) -> Version {
    text.parse().unwrap()
}

/// A device in a folder of its own, and the server it believes.
struct Device {
    folder: tempfile::TempDir,
    server: Publisher,
}

impl Device {
    fn new() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
            server: Publisher::default(),
        }
    }
    fn file(&self) -> PathBuf {
        self.folder.path().join("updates.json")
    }
    /// The app starts in this version.
    fn start(&self, version: &str) -> Updates {
        let source = self.server.source();
        Updates::open(self.file(), source, v(version), "linux-x86_64", v("7"), NOW)
    }
}

fn offered(u: &Updates) -> Option<String> {
    u.state().offer.map(|o| o.version.to_string())
}

#[test]
fn looks_and_installs_unless_the_user_switches_it_off() {
    let d = Device::new();
    let mut u = d.start("0.1.1");
    assert!(u.state().allowed && u.state().by_itself);
    // Not in the first minute after a start.
    let next = u.next_look(NOW).unwrap() - NOW;
    assert!((60_000..=600_000).contains(&next), "{next}");
    u.allow(false);
    u.set_by_itself(false);
    let mut u = d.start("0.1.1");
    assert!(!u.state().allowed && !u.state().by_itself);
    assert_eq!(u.next_look(NOW + 1000 * HOUR), None);
    assert_eq!(u.look(false, NOW + 1000 * HOUR), None);
    u.allow(true);
    assert_eq!(u.next_look(NOW), Some(NOW));
}

#[test]
fn once_a_day_whatever_comes_of_it() {
    let d = Device::new();
    let mut u = d.start("0.1.1");
    u.allow(true);
    let there = u.look(false, NOW).unwrap();
    assert!(there.ends_with("/latest/download/update.json"));
    assert!(u.next_look(NOW).unwrap() >= NOW + 20 * HOUR);
    assert!(u.answer(b"<html>", false, NOW).is_err());
    assert!(u.next_look(NOW).unwrap() >= NOW + 20 * HOUR);
    assert_eq!(u.state().checked_ms, None);
    // Being offline costs nobody anything.
    u.no_answer(NOW);
    assert_eq!(u.next_look(NOW), Some(NOW + HOUR));
}

#[test]
fn only_the_user_can_ask_before_its_time() {
    let d = Device::new();
    let mut u = d.start("0.1.1");
    assert!(u.look(false, NOW).is_some());
    // It crashed over the answer and starts again.
    let mut u = d.start("0.1.1");
    assert_eq!(u.look(false, NOW), None);
    assert!(u.look(true, NOW).is_some());
    // The answer came to nothing, but by then the user has said no.
    u.no_answer(NOW);
    u.allow(false);
    assert_eq!(u.look(false, NOW + HOUR), None);
}

#[test]
fn a_newer_version_is_offered_and_remembered() {
    let d = Device::new();
    let mut u = d.start("0.1.1");
    let file = d.server.sign(&release("0.1.2"));
    assert_eq!(u.answer(&file, false, NOW), Ok(Found::Newer));
    assert_eq!(u.state().checked_ms, Some(NOW));
    assert_eq!(offered(&u).as_deref(), Some("0.1.2"));
    assert_eq!(offered(&d.start("0.1.1")).as_deref(), Some("0.1.2"));
    // A bad answer takes nothing back.
    assert!(u.answer(b"", true, NOW).is_err());
    assert_eq!(offered(&u).as_deref(), Some("0.1.2"));
    // Somebody else's server means nothing to it.
    let other = Device {
        folder: d.folder,
        server: Publisher::default(),
    };
    assert_eq!(offered(&other.start("0.1.1")), None);
}

#[test]
fn never_backwards() {
    let d = Device::new();
    let mut u = d.start("0.1.2");
    for version in ["0.1.1", "0.1.2"] {
        let file = d.server.sign(&release(version));
        assert_eq!(u.answer(&file, true, NOW), Ok(Found::Newest));
        assert_eq!(offered(&u), None);
    }
    let old = d.server.sign(&release("0.1.1"));
    assert_eq!(u.answer(&old, true, NOW), Err(Invalid::Old));
    assert_eq!(d.start("0.1.2").answer(&old, true, NOW), Err(Invalid::Old));
}

#[test]
fn a_new_key_ends_what_the_old_one_was_used_for() {
    let mut d = Device::new();
    let made_up = d.server.sign(&release("4294967295.0.0"));
    d.start("0.1.1").answer(&made_up, false, NOW).unwrap();
    d.server = Publisher::default();
    let mut u = d.start("0.1.2");
    let next = d.server.sign(&release("0.1.3"));
    assert_eq!(u.answer(&next, false, NOW), Ok(Found::Newer));
}

#[test]
fn what_was_skipped_stays_away_until_somebody_asks() {
    let d = Device::new();
    let mut u = d.start("0.1.1");
    let second = d.server.sign(&release("0.1.2"));
    u.answer(&second, false, NOW).unwrap();
    u.skip(v("0.1.2"));
    u.answer(&second, false, NOW).unwrap();
    assert_eq!(offered(&u), None);
    assert_eq!(offered(&d.start("0.1.1")), None);
    u.answer(&second, true, NOW).unwrap();
    assert_eq!(offered(&u).as_deref(), Some("0.1.2"));
    assert!(u.state().offer.unwrap().by_hand, "but no more than that");
    u.skip(v("0.1.2"));
    u.answer(&d.server.sign(&release("0.1.3")), false, NOW)
        .unwrap();
    assert_eq!(offered(&u).as_deref(), Some("0.1.3"));
    assert!(!u.state().offer.unwrap().by_hand);
}

#[test]
fn a_no_is_kept_once_the_disk_takes_it() {
    let d = Device::new();
    let mut u = d.start("0.1.1");
    // Nothing can be put in place of a folder with something in it.
    std::fs::create_dir_all(d.file().join("full")).unwrap();
    u.allow(false);
    std::fs::remove_dir_all(d.file()).unwrap();
    u.save_again();
    assert!(!d.start("0.1.1").state().allowed);
}

#[test]
fn a_system_that_is_too_old_is_told_so() {
    let d = Device::new();
    let mut u = d.start("0.1.1");
    let mut r = release("0.2.0");
    r.builds.get_mut("linux-x86_64").unwrap().needs = Some(v("7.1"));
    let found = u.answer(&d.server.sign(&r), true, NOW);
    assert_eq!(found, Ok(Found::NotForThisSystem(v("0.2.0"))));
    assert_eq!(offered(&u), None);
}

#[test]
fn only_the_very_file_will_do() {
    let d = Device::new();
    let mut u = d.start("0.1.1");
    u.answer(&d.server.sign(&release("0.1.2")), false, NOW)
        .unwrap();
    let offer = u.state().offer.unwrap();
    let file = d.folder.path().join("download");
    for (content, good) in [
        ("new", true),
        ("neW", false),
        ("ne", false),
        ("new!", false),
    ] {
        std::fs::write(&file, content).unwrap();
        assert_eq!(offer.matches(&file).unwrap(), good, "{content}");
    }
    assert!(offer.matches(&d.folder.path().join("nothing")).is_err());
}

#[test]
fn says_what_became_of_an_update() {
    let d = Device::new();
    // Somebody new has nothing to hear about.
    assert_eq!(d.start("0.1.1").news(), None);
    assert_eq!(d.start("0.1.1").news(), None);
    // However it came.
    assert_eq!(d.start("0.1.2").news(), Some(News::Updated));
    assert_eq!(d.start("0.1.2").news(), None);

    // As we would do it, and all goes well.
    d.start("0.1.2").installing(v("0.1.3")).unwrap();
    let mut u = d.start("0.1.3");
    assert_eq!(u.news(), Some(News::Updated));
    assert!(!crate::is_settled(&d.file()));
    u.runs_well();
    assert!(crate::is_settled(&d.file()));

    // The old one is still there. It isn't tried again every day.
    let next = d.server.sign(&release("0.1.4"));
    u.answer(&next, false, NOW).unwrap();
    assert!(!u.state().offer.unwrap().by_hand);
    u.installing(v("0.1.4")).unwrap();
    let mut u = d.start("0.1.3");
    assert_eq!(u.news(), Some(News::NotInstalled(v("0.1.4"))));
    assert!(u.state().offer.unwrap().by_hand);
    assert_eq!(d.start("0.1.3").news(), None);

    // The new one didn't start and was taken out.
    let mut u = d.start("0.1.3");
    u.installing(v("0.1.4")).unwrap();
    crate::was_taken_out(&d.file());
    let mut u = d.start("0.1.3");
    assert_eq!(u.news(), Some(News::WouldNotStart(v("0.1.4"))));
    assert_eq!(offered(&u), None);
    assert_eq!(d.start("0.1.3").news(), None);
    u.answer(&next, true, NOW).unwrap();
    assert!(u.state().offer.unwrap().by_hand);
}

#[test]
fn a_damaged_file_counts_as_none() {
    let d = Device::new();
    d.start("0.1.1").allow(false);
    std::fs::write(d.file(), "{\"allowed\": tr").unwrap();
    assert_eq!(
        d.start("0.1.1").state(),
        Device::new().start("0.1.1").state()
    );
}
