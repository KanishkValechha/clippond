//! What the pairing screen shows, and what still counts as proof of having
//! seen it.

use super::{MAX_ADDRS, pair_link::PairLink};
use crate::{api::PairingError, identity::DeviceId, net::PathAddr};
use std::fmt;

/// How long an [`Offer`] lasts.
pub const OFFER_MS: u64 = 120_000;

const MAX_TRIES: u8 = 3;

/// And for one pairing screen, however many codes it shows.
const MAX_TRIES_IN_ALL: u8 = 10;

/// What the pairing screen shows. It adds one device at most, by either method,
/// so put a new one in its place after each success.
pub struct Offer {
    pub(super) secret: [u8; 16],
    pub(super) code: String,
    expires_ms: u64,
    pub(super) wrong_codes: u8,
    /// Wrong codes for the offers before this one.
    wrong_before: u8,
    used: bool,
}

impl Offer {
    /// `now_ms` is from the boot clock.
    pub fn new(now_ms: u64) -> Offer {
        let mut secret = [0; 16];
        getrandom::fill(&mut secret).expect("the system has random numbers");
        Offer {
            secret,
            code: random_code(),
            expires_ms: now_ms.saturating_add(OFFER_MS),
            wrong_codes: 0,
            wrong_before: 0,
            used: false,
        }
    }

    /// The next offer for the same pairing screen. A code that was cancelled
    /// stays cancelled, and a screen left open gives nobody guesses for ever.
    pub fn renew(&self, now_ms: u64) -> Offer {
        let wrong_before = self.wrong_before.saturating_add(self.wrong_codes);
        let cancelled = self.wrong_codes >= MAX_TRIES || wrong_before >= MAX_TRIES_IN_ALL;
        let wrong_codes = if cancelled { MAX_TRIES } else { 0 };
        Offer {
            wrong_codes,
            wrong_before,
            ..Offer::new(now_ms)
        }
    }

    /// It has added a device, so there has to be a new one.
    pub(crate) fn is_used(&self) -> bool {
        self.used
    }

    /// None after three wrong codes, and once the offer has been used.
    pub fn code(&self) -> Option<String> {
        (self.wrong_codes < MAX_TRIES && !self.used).then(|| self.code.clone())
    }

    /// What the QR code holds. Keeps the first 16 addresses.
    pub fn link(&self, me: DeviceId, addrs: &[PathAddr], expires_unix_s: u64) -> String {
        let addrs = addrs.iter().take(MAX_ADDRS).copied().collect();
        PairLink {
            key: me,
            addrs,
            expires_unix_s,
            secret: self.secret,
        }
        .to_string()
    }

    fn check_open(&self, now_ms: u64) -> Result<(), PairingError> {
        if self.used || now_ms >= self.expires_ms {
            Err(PairingError::Expired)
        } else {
            Ok(())
        }
    }

    // Any number of exchanges may be under way, so a stranger who stalls is in
    // nobody's way. What counts is decided here, under the lock: three wrong
    // codes between all of them, and one device. Each exchange remembers the
    // secret, because the engine may put a new offer in this one's place.

    /// Gives the secret if the joiner has it too.
    pub(super) fn check_link(
        &self,
        now_ms: u64,
        proves: impl Fn(&[u8; 32]) -> bool,
    ) -> Result<[u8; 16], PairingError> {
        self.check_open(now_ms)?;
        // A wrong secret is almost always from a QR code that has been renewed.
        if proves(&link_key(&self.secret)) {
            Ok(self.secret)
        } else {
            Err(PairingError::Expired)
        }
    }

    pub(super) fn start_code(&self, now_ms: u64) -> Result<([u8; 16], String), PairingError> {
        self.check_open(now_ms)?;
        Ok((self.secret, self.code().ok_or(PairingError::TooManyTries)?))
    }

    /// Counts the try before the joiner can learn how it went.
    pub(super) fn judge_code(
        &mut self,
        secret: &[u8; 16],
        now_ms: u64,
        right: bool,
    ) -> Result<(), PairingError> {
        self.check_same(secret, now_ms)?;
        // Another exchange may have used the last try while this one ran.
        if self.wrong_codes >= MAX_TRIES {
            return Err(PairingError::TooManyTries);
        }
        if right {
            return Ok(());
        }
        self.wrong_codes += 1;
        Err(if self.wrong_codes < MAX_TRIES {
            PairingError::WrongCode
        } else {
            PairingError::TooManyTries
        })
    }

    /// Only the first exchange to get this far adds its device.
    pub(super) fn use_up(&mut self, secret: &[u8; 16], now_ms: u64) -> Result<(), PairingError> {
        self.check_same(secret, now_ms)?;
        self.used = true;
        Ok(())
    }

    fn check_same(&self, secret: &[u8; 16], now_ms: u64) -> Result<(), PairingError> {
        if self.secret != *secret {
            Err(PairingError::Expired)
        } else {
            self.check_open(now_ms)
        }
    }
}

impl fmt::Debug for Offer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Offer").finish_non_exhaustive()
    }
}

/// Every code from 000000 to 999999 is equally likely.
pub(super) fn random_code() -> String {
    const CODES: u32 = 1_000_000;
    loop {
        let n = getrandom::u32().expect("the system has random numbers");
        // The top of the range is not a whole million and would favour low codes.
        if n < u32::MAX / CODES * CODES {
            return format!("{:06}", n % CODES);
        }
    }
}

pub(super) fn link_key(secret: &[u8; 16]) -> [u8; 32] {
    blake3::derive_key("clipsync 2026 pairing link secret", secret)
}
