//! What is known about new versions, for Kotlin. It fetches and installs, and
//! `clippond-update` decides when to look and what to believe.

use clippond_update::{Found, Invalid, LIMIT, News, Source, Version, page};
use std::{
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Every call may read or write a file, so don't call it on the main thread.
#[derive(uniffi::Object)]
pub struct Updates(Mutex<clippond_update::Updates>);

#[derive(Clone, PartialEq, uniffi::Record)]
pub struct UpdateState {
    /// Whether we look for new versions.
    pub allowed: bool,
    pub by_itself: bool,
    pub checked_ms: Option<u64>,
    pub offer: Option<UpdateOffer>,
}

/// A newer version that runs on this phone.
#[derive(Clone, PartialEq, uniffi::Record)]
pub struct UpdateOffer {
    pub version: String,
    pub notes: String,
    pub page: String,
    pub url: String,
    pub size: u64,
    /// It was skipped before, so it doesn't install by itself.
    pub by_hand: bool,
}

#[derive(Clone, PartialEq, Debug, uniffi::Enum)]
pub enum UpdateFound {
    Newest,
    Newer,
    NotForThisAndroid { version: String },
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum UpdateError {
    #[error("this isn't what we signed")]
    NotOurs,
    #[error("this is signed by us, and still of no use")]
    NoUse,
}

/// None if this build `pretends` and wasn't made for a test of this very thing. `folder` must not be in a backup, and `version`
/// is the app's own.
#[uniffi::export]
pub fn open_updates(
    folder: String,
    version: String,
    android: u32,
    pretends: bool,
    now_ms: u64,
) -> Option<Arc<Updates>> {
    let source = Source::built_in(pretends)?;
    let version = version.parse().ok()?;
    Some(Updates::new(&folder, source, version, android, now_ms))
}

/// The page that says what is new in a version.
#[uniffi::export]
pub fn page_of(version: String) -> Option<String> {
    version.parse().ok().map(page)
}

/// The longest `update.json` that is read.
#[uniffi::export]
pub fn update_limit() -> u64 {
    LIMIT as u64
}

impl Updates {
    fn new(folder: &str, source: Source, version: Version, android: u32, now: u64) -> Arc<Self> {
        let file = Path::new(folder).join("updates.json");
        let android = android.to_string().parse().unwrap_or_default();
        Arc::new(Self(Mutex::new(clippond_update::Updates::open(
            file,
            source,
            version,
            "android-aarch64",
            android,
            now,
        ))))
    }

    fn lock(&self) -> MutexGuard<'_, clippond_update::Updates> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[uniffi::export]
impl Updates {
    /// Whether another version ran here before this one. Only the first call after a
    /// start can say so. Android itself puts a version in place or leaves the old one,
    /// so there is no other news.
    pub fn was_updated(&self) -> bool {
        self.lock().news() == Some(News::Updated)
    }

    pub fn state(&self) -> UpdateState {
        let state = self.lock().state();
        UpdateState {
            allowed: state.allowed,
            by_itself: state.by_itself,
            checked_ms: state.checked_ms,
            offer: state.offer.map(|o| UpdateOffer {
                version: o.version.to_string(),
                notes: o.notes,
                page: o.page,
                url: o.url,
                size: o.size,
                by_hand: o.by_hand,
            }),
        }
    }

    pub fn allow(&self, yes: bool) {
        self.lock().allow(yes);
    }
    pub fn set_by_itself(&self, on: bool) {
        self.lock().set_by_itself(on);
    }
    /// The version that is offered now.
    pub fn skip(&self) {
        let mut updates = self.lock();
        if let Some(offer) = updates.state().offer {
            updates.skip(offer.version);
        }
    }

    /// See [`clippond_update::Updates::save_again`].
    pub fn save_again(&self) {
        self.lock().save_again();
    }
    /// When to look next, or None if the user doesn't want it.
    pub fn next_look(&self, now_ms: u64) -> Option<u64> {
        self.lock().next_look(now_ms)
    }
    /// Where to look, or None if nobody asked for it and it isn't time.
    pub fn look(&self, asked: bool, now_ms: u64) -> Option<String> {
        self.lock().look(asked, now_ms)
    }
    /// The server couldn't be reached.
    pub fn no_answer(&self, now_ms: u64) {
        self.lock().no_answer(now_ms);
    }
    /// Takes in what was there.
    pub fn answer(
        &self,
        file: Vec<u8>,
        asked: bool,
        now_ms: u64,
    ) -> Result<UpdateFound, UpdateError> {
        let found = self.lock().answer(&file, asked, now_ms);
        let found = found.map_err(|why| match why {
            Invalid::Unreadable | Invalid::Signature => UpdateError::NotOurs,
            Invalid::Old | Invalid::Unknown => UpdateError::NoUse,
        })?;
        match found {
            Found::Newest => Ok(UpdateFound::Newest),
            Found::Newer => Ok(UpdateFound::Newer),
            Found::NotForThisSystem(v) => Ok(UpdateFound::NotForThisAndroid {
                version: v.to_string(),
            }),
        }
    }

    /// Whether this file is the one that is offered, to the last byte.
    pub fn is_offered(&self, file: String) -> bool {
        let offer = self.lock().state().offer;
        offer.is_some_and(|o| o.matches(Path::new(&file)).unwrap_or(false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clippond_update::testing::{Publisher, release};

    const NOW: u64 = 1_800_000_000_000;

    #[test]
    fn offers_what_was_signed_and_runs_here() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().to_str().unwrap();
        let server = Publisher::default();
        let this = "0.1.1".parse().unwrap();
        let updates = Updates::new(path, server.source(), this, 33, NOW);
        updates.allow(false);
        assert_eq!(updates.next_look(NOW), None, "the user has said no");
        updates.allow(true);
        assert_eq!(updates.next_look(NOW), Some(NOW));
        let there = updates.look(false, NOW).unwrap();
        assert!(there.ends_with("update.json"));
        // Android starts a job again if the app crashed in the middle of it.
        assert_eq!(updates.look(false, NOW), None);

        let other = Publisher::default().sign(&release("99.0.0"));
        let refused = updates.answer(other, false, NOW);
        assert!(matches!(refused, Err(UpdateError::NotOurs)));
        assert!(updates.state().offer.is_none());

        let mut signed = release("99.0.0");
        let ours = signed.builds.get_mut("android-aarch64").unwrap();
        ours.needs = Some("34".parse().unwrap());
        let too_new = updates.answer(server.sign(&signed), false, NOW);
        let version = "99.0.0".into();
        assert_eq!(too_new.unwrap(), UpdateFound::NotForThisAndroid { version });

        let found = updates.answer(server.sign(&release("99.0.1")), false, NOW);
        assert_eq!(found.unwrap(), UpdateFound::Newer);
        assert_eq!(updates.state().offer.unwrap().version, "99.0.1");
        let older = updates.answer(server.sign(&signed), false, NOW);
        assert!(matches!(older, Err(UpdateError::NoUse)));
        let mut strange = release("99.0.2");
        strange.schema = 2;
        let strange = updates.answer(server.sign(&strange), false, NOW);
        assert!(matches!(strange, Err(UpdateError::NoUse)));
        let file = folder.path().join("download");
        std::fs::write(&file, "new").unwrap();
        assert!(updates.is_offered(file.to_str().unwrap().into()));
        std::fs::write(&file, "neW").unwrap();
        assert!(!updates.is_offered(file.to_str().unwrap().into()));
        updates.skip();
        assert!(updates.state().offer.is_none());
    }

    #[test]
    fn a_debug_build_asks_nobody() {
        assert!(open_updates("/nowhere".into(), "0.1.1".into(), 33, true, NOW).is_none());
    }
}
