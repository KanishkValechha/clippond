//! `update.json`: what we sign, and the checks before any of it counts.

use crate::{source::Source, version::Version};
use data_encoding::BASE64;
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The file is about 2 KB. Nothing larger is even read.
pub const LIMIT: usize = 64 * 1024;
/// The largest program we would ever fetch.
const LARGEST: u64 = 500 * 1024 * 1024;
const NOTES_LIMIT: usize = 300;

const APP: &str = "clippond";
const SCHEMA: u32 = 1;

/// Every release has a file for each of these.
pub const SYSTEMS: [&str; 3] = ["android-aarch64", "linux-x86_64", "macos-aarch64"];

/// The file as it is on the server. The signatures are for exactly these letters,
/// so nothing has to be written the same way twice.
#[derive(Serialize, Deserialize)]
pub struct Signed {
    pub release: String,
    /// One from any of our keys is enough. Another may be from a key that only
    /// later versions know.
    pub signatures: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Release {
    pub schema: u32,
    pub app: String,
    /// Whoever has seen one takes none before it, so an old file can't pass for the
    /// newest. A bad release is therefore replaced by a later one.
    pub version: Version,
    /// One sentence about what is new.
    pub notes: String,
    pub builds: BTreeMap<String, Build>,
}

/// The file for one system.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Build {
    pub url: String,
    pub size: u64,
    /// In small hexadecimal letters.
    pub sha256: String,
    /// The oldest version of the system that it runs on.
    #[serde(default)]
    pub needs: Option<Version>,
}

/// Why a file from the server doesn't count. It says nothing about who is to blame:
/// a sign-in page of a hotel is no release either.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    /// It is something else, or damaged.
    Unreadable,
    /// None of our keys signed it.
    Signature,
    /// It is older than one we have seen.
    Old,
    /// Signed by us, but for something this version doesn't know.
    Unknown,
}

impl Release {
    /// The only way from bytes to a release. `seen` is the newest one so far.
    pub(crate) fn read(
        bytes: &[u8],
        source: &Source,
        seen: Option<Version>,
    ) -> Result<Self, Invalid> {
        if bytes.len() > LIMIT {
            return Err(Invalid::Unreadable);
        }
        let file: Signed = serde_json::from_slice(bytes).map_err(|_| Invalid::Unreadable)?;
        if !signed_by_us(&file, source) {
            return Err(Invalid::Signature);
        }
        let release: Self = serde_json::from_str(&file.release).map_err(|_| Invalid::Unknown)?;
        release.check(source)?;
        if seen.is_some_and(|seen| release.version < seen) {
            return Err(Invalid::Old);
        }
        Ok(release)
    }

    /// The same for someone who has seen none yet.
    pub fn verify(bytes: &[u8], source: &Source) -> Result<Self, Invalid> {
        Self::read(bytes, source, None)
    }

    /// Whether it makes sense. The signing tool asks the same.
    pub fn check(&self, source: &Source) -> Result<(), Invalid> {
        let builds = self.builds.values();
        let ours = self.schema == SCHEMA && self.app == APP;
        let short = self.notes.len() <= NOTES_LIMIT && !self.notes.contains(char::is_control);
        if ours && short && builds.into_iter().all(|b| b.is_sound(source)) {
            Ok(())
        } else {
            Err(Invalid::Unknown)
        }
    }

    /// One that can be signed, once it has its builds.
    pub fn new(version: Version, notes: String) -> Self {
        Self {
            schema: SCHEMA,
            app: APP.into(),
            version,
            notes,
            builds: BTreeMap::new(),
        }
    }
}

impl Build {
    fn is_sound(&self, source: &Source) -> bool {
        let hash = self.sha256.as_bytes();
        let hexadecimal = |b: &u8| b.is_ascii_digit() || (b'a'..=b'f').contains(b);
        source.offers(&self.url)
            && (1..=LARGEST).contains(&self.size)
            && hash.len() == 64
            && hash.iter().all(hexadecimal)
    }
}

fn signed_by_us(file: &Signed, source: &Source) -> bool {
    let signatures = file.signatures.iter().take(8);
    signatures
        .filter_map(|s| BASE64.decode(s.as_bytes()).ok())
        .any(|signature| {
            source.keys.iter().any(|key| {
                UnparsedPublicKey::new(&ED25519, key)
                    .verify(file.release.as_bytes(), &signature)
                    .is_ok()
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{HOME, Publisher, release};

    #[test]
    fn only_what_we_signed_counts() {
        let (us, others) = (Publisher::default(), Publisher::default());
        let source = us.source();
        let good = us.sign(&release("0.1.2"));
        assert_eq!(
            Release::read(&good, &source, "0.1.2".parse().ok()).unwrap(),
            release("0.1.2")
        );

        let read = |bytes: &[u8]| Release::read(bytes, &source, None).unwrap_err();
        assert_eq!(read(&others.sign(&release("0.1.2"))), Invalid::Signature);
        let changed = String::from_utf8(good.clone()).unwrap();
        let changed = changed.replace("0.1.2", "0.1.3");
        assert_eq!(read(changed.as_bytes()), Invalid::Signature);
        // Signed by somebody and then, beside it, by nobody.
        let mut file: Signed = serde_json::from_slice(&good).unwrap();
        file.signatures.clear();
        assert_eq!(
            read(&serde_json::to_vec(&file).unwrap()),
            Invalid::Signature
        );
        // A page of a hotel, half a file, and far too much of one.
        for junk in [&b"<html>"[..], b"", &good[..good.len() / 2]] {
            assert_eq!(read(junk), Invalid::Unreadable);
        }
        assert_eq!(read(&vec![b' '; LIMIT + 1]), Invalid::Unreadable);
    }

    #[test]
    fn the_spare_key_is_as_good() {
        let (daily, spare) = (Publisher::default(), Publisher::default());
        let source = Source::new(HOME, &[&daily.public(), &spare.public()]).unwrap();
        for key in [&daily, &spare] {
            assert!(Release::read(&key.sign(&release("0.1.2")), &source, None).is_ok());
        }
        // A signature that nobody here knows does no harm beside a good one.
        let mut file: Signed = serde_json::from_slice(&daily.sign(&release("0.1.2"))).unwrap();
        file.signatures.insert(0, "?".into());
        file.signatures.insert(0, BASE64.encode(&[7; 64]));
        assert!(Release::read(&serde_json::to_vec(&file).unwrap(), &source, None).is_ok());
    }

    #[test]
    fn an_old_file_is_refused() {
        let us = Publisher::default();
        let old = us.sign(&release("0.1.2"));
        let after = |seen: &str| Release::read(&old, &us.source(), seen.parse().ok());
        assert_eq!(after("0.1.3"), Err(Invalid::Old));
        assert!(after("0.1.2").is_ok() && after("0.1.1").is_ok());
    }

    #[test]
    fn a_signature_does_not_excuse_nonsense() {
        let us = Publisher::default();
        let refuses = |change: fn(&mut Release)| {
            let mut r = release("0.1.2");
            change(&mut r);
            Release::read(&us.sign(&r), &us.source(), None) == Err(Invalid::Unknown)
        };
        assert!(!refuses(|_| {}));
        assert!(refuses(|r| r.schema = 2));
        assert!(refuses(|r| r.app = "something else".into()));
        assert!(refuses(|r| r.notes = "x".repeat(301)));
        assert!(refuses(|r| r.notes = "a\nb".into()));
        fn build(r: &mut Release) -> &mut Build {
            r.builds.get_mut("linux-x86_64").unwrap()
        }
        assert!(refuses(|r| build(r).url = "https://example.org/x".into()));
        assert!(refuses(|r| build(r).size = 0));
        assert!(refuses(|r| build(r).size = u64::MAX));
        assert!(refuses(|r| build(r).sha256 = "ABC".into()));
        // Fields from a later version are fine.
        let text = serde_json::to_string(&release("0.1.2")).unwrap();
        let more = text.replacen('{', r#"{"later":[1,2],"#, 1);
        assert!(Release::read(&us.sign_text(more), &us.source(), None).is_ok());
    }
}
