//! For tests, also those of the apps: someone who signs releases.

use crate::{
    release::{Build, Release, SYSTEMS, Signed},
    source::Source,
};
use data_encoding::BASE64;
use ring::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};

pub const HOME: &str = "https://example.com/releases/";

/// A server with a key of its own.
pub struct Publisher(Ed25519KeyPair);

impl Default for Publisher {
    fn default() -> Self {
        let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        Self(Ed25519KeyPair::from_pkcs8(key.as_ref()).unwrap())
    }
}

impl Publisher {
    pub fn public(&self) -> String {
        BASE64.encode(self.0.public_key().as_ref())
    }
    pub fn source(&self) -> Source {
        Source::new(HOME, &[&self.public()]).unwrap()
    }
    pub fn sign(&self, release: &Release) -> Vec<u8> {
        self.sign_text(serde_json::to_string(release).unwrap())
    }
    pub fn sign_text(&self, release: String) -> Vec<u8> {
        let signatures = vec![BASE64.encode(self.0.sign(release.as_bytes()).as_ref())];
        serde_json::to_vec(&Signed {
            release,
            signatures,
        })
        .unwrap()
    }
}

/// One with a file of three letters, "new", for every system.
pub fn release(version: &str) -> Release {
    let mut r = Release::new(version.parse().unwrap(), "Faster.".into());
    for system in SYSTEMS {
        let build = Build {
            url: format!("{HOME}download/v{version}/{system}"),
            size: 3,
            sha256: "11507a0e2f5e69d5dfa40a62a1bd7b6ee57e6bcd85c67c9b8431b36fff21c437".into(),
            needs: None,
        };
        r.builds.insert(system.into(), build);
    }
    r
}
