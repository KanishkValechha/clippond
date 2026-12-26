//! What travels with a clip: when and where it was copied, what it holds, and
//! what a device says about the one it has.

use crate::{identity::DeviceId, wire};
use bytes::{Bytes, BytesMut};
use clippond_clipboard::{ClipData, ClipId, Format};
use serde::{Deserialize, Serialize};

/// Far more copies than anybody makes in one millisecond.
pub(super) const MAX_COUNTER: u32 = 1 << 20;

/// When something was copied, by the clock that all the devices share. Always
/// larger than any stamp its device had seen.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct Stamp {
    pub ms: u64,
    pub counter: u32,
}

impl Stamp {
    fn from_wire(ms: u64, counter: u32) -> Option<Self> {
        (counter <= MAX_COUNTER).then_some(Self { ms, counter })
    }
    pub(super) fn next(self) -> Self {
        if self.counter < MAX_COUNTER {
            Self {
                counter: self.counter + 1,
                ..self
            }
        } else {
            Self {
                ms: self.ms.saturating_add(1),
                counter: 0,
            }
        }
    }
}

/// What decides between two clips. The ID matters only if the stamps are equal.
pub type Rank = (Stamp, ClipId);

#[derive(Clone, PartialEq, Debug)]
pub struct ClipMeta {
    pub id: ClipId,
    /// The device it was copied on.
    pub origin: DeviceId,
    pub stamp: Stamp,
    pub hash: [u8; 32],
    pub parts: Vec<(Format, u64)>,
}

impl ClipMeta {
    pub fn rank(&self) -> Rank {
        (self.stamp, self.id)
    }
    pub fn size(&self) -> u64 {
        self.parts.iter().map(|(_, n)| n).sum()
    }
    pub fn is_small(&self) -> bool {
        self.size() <= wire::INLINE_MAX
    }

    /// Checks everything a peer could get wrong before any content is kept.
    /// Only the stamp still has to pass `SyncState::believed`.
    pub fn from_wire(c: &wire::Clip) -> Option<Self> {
        let stamp = Stamp::from_wire(c.stamp_ms, c.stamp_counter)?;
        if c.parts.is_empty() || c.parts.len() > 8 {
            return None;
        }
        let mut parts: Vec<(Format, u64)> = Vec::new();
        for p in &c.parts {
            let f = match p.format {
                1 => Format::Text,
                2 => Format::Html,
                3 => Format::Rtf,
                4 => Format::Png,
                _ => return None,
            };
            if p.size == 0 || p.size > wire::CLIP_MAX || parts.iter().any(|(k, _)| *k == f) {
                return None;
            }
            parts.push((f, p.size));
        }
        Some(Self {
            id: ClipId(c.id.as_slice().try_into().ok()?),
            origin: DeviceId::from_slice(&c.origin)?,
            stamp,
            hash: c.hash.as_slice().try_into().ok()?,
            parts,
        })
    }

    pub fn to_wire(&self, age_ms: u64, inline: Option<Bytes>) -> wire::Clip {
        wire::Clip {
            id: self.id.0.to_vec(),
            origin: self.origin.0.to_vec(),
            stamp_ms: self.stamp.ms,
            stamp_counter: self.stamp.counter,
            age_ms,
            hash: self.hash.to_vec(),
            parts: self
                .parts
                .iter()
                .map(|(f, size)| wire::Part {
                    format: match f {
                        Format::Text => 1,
                        Format::Html => 2,
                        Format::Rtf => 3,
                        Format::Png => 4,
                        // `changed` leaves neither in a clip.
                        Format::Files | Format::Url => 0,
                    },
                    size: *size,
                })
                .collect(),
            inline,
        }
    }

    /// Splits the joined bytes back into formats and checks them.
    pub fn assemble(&self, all: Bytes) -> Option<ClipData> {
        if all.len() as u64 != self.size() {
            return None;
        }
        let mut at = 0;
        let mut data = ClipData::default();
        for (f, n) in &self.parts {
            let b = all.slice(at..at + *n as usize);
            at += *n as usize;
            match f {
                Format::Text | Format::Html if std::str::from_utf8(&b).is_err() => return None,
                Format::Png if !clippond_clipboard::png_is_reasonable(&b) => return None,
                _ => {}
            }
            data.parts.push((*f, b));
        }
        (content_hash(&data) == self.hash).then_some(data)
    }
}

/// A clip with its content.
#[derive(Clone)]
pub struct OutClip {
    pub meta: ClipMeta,
    pub data: ClipData,
}

/// What a device says it holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Told {
    pub id: ClipId,
    pub stamp: Stamp,
    pub age_ms: u64,
    /// It can't be had from there. A password, for example.
    pub private: bool,
}

impl Told {
    /// None if it holds nothing, or says something absurd. Its stamp still has
    /// to pass `SyncState::believed`.
    pub fn from_wire(c: &wire::ClipState) -> Option<Self> {
        Some(Self {
            id: ClipId(c.id.as_slice().try_into().ok()?),
            stamp: Stamp::from_wire(c.stamp_ms, c.stamp_counter)?,
            age_ms: c.age_ms,
            private: c.private,
        })
    }
    pub fn to_wire(told: Option<Self>, paused: bool, looking: bool) -> wire::ClipState {
        let nothing = wire::ClipState {
            paused,
            looking,
            ..Default::default()
        };
        told.map_or(nothing, |t| wire::ClipState {
            id: t.id.0.to_vec(),
            stamp_ms: t.stamp.ms,
            stamp_counter: t.stamp.counter,
            age_ms: t.age_ms,
            private: t.private,
            paused,
            looking,
        })
    }
    pub fn rank(&self) -> Rank {
        (self.stamp, self.id)
    }
}

pub fn content_hash(d: &ClipData) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    for (f, b) in &d.parts {
        h.update(&[*f as u8]);
        h.update(&(b.len() as u64).to_le_bytes());
        h.update(b);
    }
    *h.finalize().as_bytes()
}

pub fn join(d: &ClipData) -> Bytes {
    if let [(_, only)] = d.parts.as_slice() {
        return only.clone();
    }
    let mut b = BytesMut::with_capacity(d.len());
    for (_, p) in &d.parts {
        b.extend_from_slice(p);
    }
    b.freeze()
}

pub fn new_id() -> ClipId {
    let mut b = [0; 16];
    getrandom::fill(&mut b).expect("the system has randomness");
    ClipId(b)
}
