//! Where updates come from, and whose signature counts.
//!
//! Both are part of the program and nothing can change them while it runs. A test
//! builds a program of its own with a server on this computer and a throwaway key:
//! `CLIPPOND_TEST_UPDATES="<address> <public key>" cargo build ...`

use crate::version::Version;

const HOME: &str = "https://github.com/KanishkValechha/clippond/releases/";

/// Public keys in base64: the one for every day, and a spare that is kept apart
/// from it. Either is enough.
const KEYS: &[&str] = &[
    "ehnp469nq29xvb3pf/5oSa0U3+Arv0nIBnd3zbZ1OhQ=",
    "kO2HZ9uvqETNqaBX0hxvcEQeKAxDRqqxv1vKvq/p3pc=",
];

const TEST: Option<&str> = option_env!("CLIPPOND_TEST_UPDATES");

/// Whether this program was built to test updates, and is nobody's app.
pub const fn is_for_a_test() -> bool {
    TEST.is_some()
}

/// Where to look, and what to believe.
#[derive(Clone, Debug)]
pub struct Source {
    /// Every file has to come from below this address.
    home: String,
    pub(crate) keys: Vec<Vec<u8>>,
}

impl Source {
    /// None if this program only `pretends` to be somebody's app, and wasn't built to
    /// test updates either.
    pub fn built_in(pretends: bool) -> Option<Self> {
        match TEST {
            Some(test) => test
                .split_once(' ')
                .and_then(|(home, key)| Self::new(home, &[key])),
            // The keys are in no program that was built for a test. `release.sh` goes by that.
            None if pretends => None,
            None => Self::new(HOME, KEYS),
        }
    }

    /// `home` ends with a slash. None without a key that can be read.
    pub fn new(home: &str, keys: &[&str]) -> Option<Self> {
        let keys = keys.iter();
        let keys: Vec<_> = keys
            .filter_map(|k| data_encoding::BASE64.decode(k.as_bytes()).ok())
            .collect();
        (!keys.is_empty()).then(|| Self {
            home: home.into(),
            keys,
        })
    }

    /// The signed file of the newest release. GitHub leads there from a fixed
    /// address, whatever that release is called.
    pub fn address(&self) -> String {
        format!("{}latest/download/update.json", self.home)
    }

    /// Whether we would fetch a file from there.
    pub(crate) fn offers(&self, url: &str) -> bool {
        let rest = url.strip_prefix(self.home.as_str());
        // Nothing in there may lead out again, or confuse a program it is given to.
        let plain = |b: u8| b.is_ascii_alphanumeric() || b"/._-+".contains(&b);
        rest.is_some_and(|r| !r.is_empty() && r.bytes().all(plain) && !r.contains(".."))
    }
}

/// The page that says what is new in a version.
pub fn page(version: Version) -> String {
    format!("{HOME}tag/v{version}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_come_from_our_releases_only() {
        let s = Source::new(HOME, &["AAAA"]).unwrap();
        assert!(
            s.address()
                .ends_with("/releases/latest/download/update.json")
        );
        assert!(s.offers(&format!("{HOME}download/v0.1.2/Clippond-0.1.2.apk")));
        for wrong in [
            HOME.into(),
            format!("{HOME}../../../other/releases/x"),
            format!("{HOME}download/x?y"),
            format!("{HOME}download/a b"),
            "http://github.com/KanishkValechha/clippond/releases/x".into(),
            "https://github.com.example.com/".into(),
        ] {
            assert!(!s.offers(&wrong), "{wrong}");
        }
        assert!(Source::new(HOME, &[]).is_none());
    }
}
