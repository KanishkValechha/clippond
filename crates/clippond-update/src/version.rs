//! Versions such as 0.1.2, and how to compare them.

use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

/// Three numbers. What is missing at the end counts as 0, so "13" is 13.0.0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Version([u32; 3]);

impl FromStr for Version {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let wrong = || "That is not a version.".to_string();
        let mut numbers = [0; 3];
        for (i, part) in text.split('.').enumerate() {
            // `parse` would take a sign as well.
            if !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(wrong());
            }
            *numbers.get_mut(i).ok_or_else(wrong)? = part.parse().map_err(|_| wrong())?;
        }
        Ok(Self(numbers))
    }
}

impl TryFrom<String> for Version {
    type Error = String;
    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl From<Version> for String {
    fn from(v: Version) -> Self {
        v.to_string()
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c] = self.0;
        write!(f, "{a}.{b}.{c}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        text.parse().unwrap()
    }

    #[test]
    fn numbers_and_not_letters_decide() {
        assert!(v("0.1.10") > v("0.1.9"));
        assert!(v("1.0.0") > v("0.99.99"));
        assert_eq!(v("13"), v("13.0.0"));
        assert_eq!(v("0.1.1").to_string(), "0.1.1");
        for wrong in [
            "",
            "v1",
            "1.2.3.4",
            "1..2",
            "+1.2",
            "1.2-beta",
            "99999999999",
        ] {
            assert!(wrong.parse::<Version>().is_err(), "{wrong}");
        }
    }
}
