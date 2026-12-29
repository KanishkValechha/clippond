//! What an app asks and tells about updates.

use crate::{
    kept::Kept,
    release::{Build, Invalid, Release},
    schedule,
    source::{Source, is_for_a_test, page},
    version::Version,
};
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

/// The state of updates on this device. Every change is on the disk when the call
/// returns, if the disk takes it. If not, it holds until the app quits.
pub struct Updates {
    file: PathBuf,
    source: Source,
    version: Version,
    /// As in [`crate::SYSTEMS`].
    system: String,
    system_version: Version,
    kept: Kept,
    newest: Option<Release>,
    /// The disk didn't take the last change.
    is_unsaved: bool,
    /// Not before this, because the app has only just started.
    quiet_until: u64,
}

/// What a screen shows.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// Whether we look for new versions.
    pub allowed: bool,
    pub by_itself: bool,
    pub checked_ms: Option<u64>,
    /// Newer than this version, runs here, and wasn't skipped.
    pub offer: Option<Offer>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub version: Version,
    pub notes: String,
    pub page: String,
    pub url: String,
    pub size: u64,
    /// Only the user can bring it in, as it was skipped or failed before.
    pub by_hand: bool,
    sha256: String,
}

/// What came of looking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    Newest,
    Newer,
    /// There is a newer one, but it needs a newer system.
    NotForThisSystem(Version),
}

/// What happened between the last run and this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    Updated,
    /// This version should have taken our place and didn't.
    NotInstalled(Version),
    /// It did, but it wouldn't start, so we are back.
    WouldNotStart(Version),
}

impl Updates {
    /// `file` is `updates.json` in the profile folder.
    pub fn open(
        file: PathBuf,
        source: Source,
        version: Version,
        system: &str,
        system_version: Version,
        now: u64,
    ) -> Self {
        let kept = Kept::load(&file);
        // If a new key has replaced the one that signed it, it counts for nothing. Nobody
        // is then held back by a version that a thief of the old key made up.
        let newest = kept.newest.as_ref();
        let newest = newest.and_then(|n| Release::read(n.as_bytes(), &source, None).ok());
        // A test has nothing more important to do.
        let quiet_until = if is_for_a_test() {
            now
        } else {
            schedule::after_start(now, chance())
        };
        Self {
            file,
            source,
            version,
            system: system.into(),
            system_version,
            kept,
            newest,
            is_unsaved: false,
            quiet_until,
        }
    }

    /// Call it once at each start.
    pub fn news(&mut self) -> Option<News> {
        let kept = &mut self.kept;
        let before = kept.ran.replace(self.version);
        let news = if let Some(v) = kept.failed.take() {
            // It would fail again. The user can still ask for it.
            kept.skipped = Some(v);
            Some(News::WouldNotStart(v))
        } else if let Some(v) = kept.installing.filter(|v| *v > self.version) {
            kept.installing = None;
            // Or it would fail again every day.
            kept.by_hand = Some(v);
            Some(News::NotInstalled(v))
        } else {
            before
                .filter(|before| *before < self.version)
                .map(|_| News::Updated)
        };
        self.save();
        news
    }

    /// This version works. Whoever put it in place needn't take it out again.
    pub fn runs_well(&mut self) {
        if self.kept.installing.take().is_some() {
            self.save();
        }
    }

    pub fn state(&self) -> State {
        State {
            allowed: self.kept.allowed,
            by_itself: self.kept.by_itself,
            checked_ms: self.kept.checked_ms,
            offer: self.offer(),
        }
    }

    fn offer(&self) -> Option<Offer> {
        let (release, build) = self.newer()?;
        let wanted = self.kept.skipped != Some(release.version) && self.runs_here(build);
        wanted.then(|| Offer {
            version: release.version,
            notes: release.notes.clone(),
            page: page(release.version),
            url: build.url.clone(),
            size: build.size,
            by_hand: self.kept.by_hand == Some(release.version),
            sha256: build.sha256.clone(),
        })
    }

    fn newer(&self) -> Option<(&Release, &Build)> {
        let newest = self.newest.as_ref()?;
        let newer = newest.version > self.version;
        newer.then_some((newest, newest.builds.get(&self.system)?))
    }

    fn runs_here(&self, build: &Build) -> bool {
        build.needs.is_none_or(|needs| needs <= self.system_version)
    }

    /// The user's word on whether we may look. Yes means that we look now.
    pub fn allow(&mut self, yes: bool) {
        self.kept.allowed = yes;
        if yes {
            (self.kept.next_ms, self.quiet_until) = (0, 0);
        }
        self.save();
    }

    pub fn set_by_itself(&mut self, on: bool) {
        self.kept.by_itself = on;
        self.save();
    }

    pub fn skip(&mut self, version: Version) {
        self.kept.skipped = Some(version);
        self.save();
    }

    /// When to look next, or None if we may not.
    pub fn next_look(&self, now: u64) -> Option<u64> {
        self.kept.allowed.then(|| {
            let due = schedule::is_due(self.kept.next_ms, now);
            let next = if due { now } else { self.kept.next_ms };
            next.max(self.quiet_until)
        })
    }

    /// Where to look. Call it right before asking there. If the app crashes over the
    /// answer, it still won't ask again before tomorrow. None if nobody `asked` for it
    /// and it isn't time, or the user doesn't want it any more.
    pub fn look(&mut self, asked: bool, now: u64) -> Option<String> {
        let may = self.kept.allowed && schedule::is_due(self.kept.next_ms, now);
        (asked || may).then(|| {
            self.kept.next_ms = schedule::after_answer(now, chance());
            self.save();
            self.source.address()
        })
    }

    /// Nobody answered, so nobody was asked. That is no news for the user.
    pub fn no_answer(&mut self, now: u64) {
        self.kept.next_ms = schedule::after_silence(now);
        self.save();
    }

    /// Takes in `update.json`. If `asked` for by the user, a version that was skipped
    /// is offered again.
    pub fn answer(&mut self, bytes: &[u8], asked: bool, now: u64) -> Result<Found, Invalid> {
        let seen = self.newest.as_ref().map(|r| r.version);
        let release = Release::read(bytes, &self.source, seen)?;
        self.kept.newest = Some(String::from_utf8_lossy(bytes).into_owned());
        self.kept.checked_ms = Some(now);
        if asked && self.kept.skipped.is_some() {
            self.kept.by_hand = self.kept.skipped.take();
        }
        self.newest = Some(release);
        self.save();
        Ok(match self.newer() {
            None => Found::Newest,
            Some((release, build)) if !self.runs_here(build) => {
                Found::NotForThisSystem(release.version)
            }
            Some(_) => Found::Newer,
        })
    }

    /// Before another version takes our place. If this can't be noted, it had
    /// better not, because nobody would notice if it doesn't start.
    pub fn installing(&mut self, version: Version) -> io::Result<()> {
        self.kept.installing = Some(version);
        self.kept.save(&self.file)
    }

    /// It came to nothing, and the user knows.
    pub fn not_installing(&mut self) {
        self.kept.installing = None;
        self.save();
    }

    /// Call it now and then. A disk that was full may have room again, and what the
    /// user has switched off must stay off.
    pub fn save_again(&mut self) {
        if self.is_unsaved {
            self.save();
        }
    }

    fn save(&mut self) {
        // Nothing here is worth disturbing anyone for.
        self.is_unsaved = self.kept.save(&self.file).is_err();
    }
}

impl Offer {
    /// Whether this is the file that was signed, to the last byte.
    pub fn matches(&self, file: &Path) -> io::Result<bool> {
        let file = File::open(file)?;
        if file.metadata()?.len() != self.size {
            return Ok(false);
        }
        let mut hash = digest::Context::new(&digest::SHA256);
        let (mut rest, mut piece) = (file.take(self.size), vec![0; 64 * 1024]);
        loop {
            match rest.read(&mut piece)? {
                0 => break,
                n => hash.update(&piece[..n]),
            }
        }
        let hash = data_encoding::HEXLOWER.encode(hash.finish().as_ref());
        Ok(hash == self.sha256)
    }
}

/// Any number, all equally likely.
fn chance() -> u32 {
    let mut bytes = [0; 4];
    // Without randomness everybody would ask at the same time of day, no more.
    let _ = SystemRandom::new().fill(&mut bytes);
    u32::from_le_bytes(bytes)
}

#[cfg(test)]
mod tests;
