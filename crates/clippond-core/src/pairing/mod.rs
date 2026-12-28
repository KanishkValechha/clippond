//! Pairs two devices over one finished `clippond-pair/1` TLS stream, by QR
//! link or by six-digit code.
//!
//! TLS tells each side which key the other holds, but not whose key it is. The
//! link or the code settles that. Every proof covers both keys and a value
//! unique to this TLS connection, so nobody can pass it on over another one.
//!
//! ```text
//!           joiner                    host
//! code      Spake
//!                                     Spake
//! both      Proof (the QR code
//!           starts here)
//!                                     Proof
//!           Info
//!                                     Info, once the joiner is saved
//! ```
//!
//! The host answers `Fail` instead when it refuses. Neither side says its name
//! or addresses before the other has proved that it saw the same screen.

mod exchange;
mod offer;
mod pair_link;
#[cfg(test)]
mod tests;

pub(crate) use exchange::host_while_open;
pub use exchange::{join_with_code, join_with_link};
pub use offer::{OFFER_MS, Offer};
pub use pair_link::PairLink;

use crate::{identity::DeviceId, net::BoxFuture, wire::PairInfo};

const MAX_ADDRS: usize = 16;

/// The engine's side of a pairing: who we are, and where the result goes.
pub trait PairSide: Send + Sync {
    fn id(&self) -> DeviceId;
    /// None if there is no room for another device. `your_epoch` depends on who
    /// is asking. See `Members::next_epoch`.
    fn info_for(&self, peer: &DeviceId) -> Option<PairInfo>;
    /// Every proof checked out. Save the device now. False, with nothing
    /// saved, if the last place went to another device meanwhile. This waits for
    /// the disk. Once it has begun, it goes on even if nobody waits for it.
    fn commit<'a>(&'a self, peer: DeviceId, info: &'a PairInfo) -> BoxFuture<'a, bool>;
}
