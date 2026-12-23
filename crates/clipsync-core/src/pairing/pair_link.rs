//! The link in the QR code.

use super::MAX_ADDRS;
use crate::{api::PairingError, identity::DeviceId, net::PathAddr};
use data_encoding::BASE64URL_NOPAD;
use std::{fmt, str::FromStr};

pub(super) const MAX_LINK: usize = 2048;
const LINK_VERSION: u64 = 1;
pub(super) const LINK_START: &str = "clipsync://pair?";

/// What a QR code holds. `Display` writes the whole link, secret included.
/// `Debug` leaves the secret out.
#[derive(Clone, PartialEq)]
pub struct PairLink {
    pub key: DeviceId,
    pub addrs: Vec<PathAddr>,
    /// Only a hint, since clocks disagree. The host decides.
    pub expires_unix_s: u64,
    pub(super) secret: [u8; 16],
}

impl fmt::Display for PairLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let secret = BASE64URL_NOPAD.encode(&self.secret);
        write!(
            f,
            "{LINK_START}v={LINK_VERSION}&k={}&s={secret}&a=",
            self.key.to_text()
        )?;
        for (i, addr) in self.addrs.iter().enumerate() {
            write!(f, "{}{addr}", if i == 0 { "" } else { "," })?;
        }
        write!(f, "&e={}", self.expires_unix_s)
    }
}

impl fmt::Debug for PairLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairLink")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

impl FromStr for PairLink {
    type Err = PairingError;

    fn from_str(s: &str) -> Result<Self, PairingError> {
        const BAD: PairingError = PairingError::BadLink;
        // Pasted links often bring a line break along.
        let s = s.trim();
        if s.len() > MAX_LINK {
            return Err(BAD);
        }
        let query = s.strip_prefix(LINK_START).ok_or(BAD)?;
        let (mut v, mut k, mut secret, mut a, mut e) = (None, None, None, None, None);
        for field in query.split('&') {
            let (name, value) = field.split_once('=').ok_or(BAD)?;
            let slot = match name {
                "v" => &mut v,
                "k" => &mut k,
                "s" => &mut secret,
                "a" => &mut a,
                "e" => &mut e,
                _ => continue,
            };
            if slot.replace(value).is_some() {
                return Err(BAD);
            }
        }
        // The version comes first, because a later one may change the rest.
        match number(v.ok_or(BAD)?).ok_or(BAD)? {
            LINK_VERSION => {}
            v if v > LINK_VERSION => return Err(PairingError::NeedsUpdate),
            _ => return Err(BAD),
        }
        let secret = BASE64URL_NOPAD
            .decode(secret.ok_or(BAD)?.as_bytes())
            .map_err(|_| BAD)?;
        // `split` gives one empty piece for an empty list.
        let addrs = a.ok_or(BAD)?;
        let addrs = if addrs.is_empty() {
            Vec::new()
        } else {
            addrs
                .split(',')
                .map(|a| a.parse().map_err(|_| BAD))
                .collect::<Result<Vec<_>, _>>()?
        };
        if addrs.len() > MAX_ADDRS {
            return Err(BAD);
        }
        Ok(PairLink {
            key: DeviceId::from_text(k.ok_or(BAD)?).ok_or(BAD)?,
            addrs,
            expires_unix_s: number(e.ok_or(BAD)?).ok_or(BAD)?,
            secret: secret.try_into().map_err(|_| BAD)?,
        })
    }
}

/// Digits only. Rust's own parser would take a plus sign too.
fn number(s: &str) -> Option<u64> {
    if s.bytes().all(|b| b.is_ascii_digit()) {
        s.parse().ok()
    } else {
        None
    }
}
