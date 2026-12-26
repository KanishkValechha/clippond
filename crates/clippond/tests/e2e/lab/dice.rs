//! Chance that can be repeated.

use super::now;

/// Bytes that look random and are the same for the same seed.
pub struct Dice(u64);

impl Dice {
    /// Different on every run, and printed so that a failure can be repeated.
    pub fn new(what: &str) -> Self {
        let given = std::env::var("CLIPPOND_SEED")
            .ok()
            .and_then(|s| s.parse().ok());
        let seed = given.unwrap_or_else(now);
        println!("{what}: CLIPPOND_SEED={seed}");
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }
    pub fn roll(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn below(&mut self, n: u64) -> u64 {
        (self.roll() >> 16) % n
    }
}
