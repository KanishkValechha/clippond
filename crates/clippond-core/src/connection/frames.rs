//! Cutting the incoming bytes into messages, and noting when they came.

use super::TlsIo;
use crate::{
    clock::Clock,
    wire::{self, Msg},
};
use bytes::{Buf, BufMut, Bytes, BytesMut};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, ReadHalf, WriteHalf},
    sync::Notify,
    time::Instant,
};

/// When the other side last sent anything, even part of a message.
pub(crate) struct LastHeard {
    start: Instant,
    at_us: AtomicU64,
    wall_ms: AtomicU64,
    clock: Arc<dyn Clock>,
    /// The user was told an answer is late, so the next byte matters.
    pub(super) wake_next: AtomicBool,
    supervisor: Arc<Notify>,
}

impl LastHeard {
    pub fn new(clock: Arc<dyn Clock>, supervisor: Arc<Notify>) -> Arc<Self> {
        Arc::new(Self {
            start: Instant::now(),
            at_us: AtomicU64::new(0),
            wall_ms: AtomicU64::new(clock.wall_ms()),
            clock,
            wake_next: AtomicBool::new(false),
            supervisor,
        })
    }
    fn mark(&self) {
        self.at_us
            .store(self.start.elapsed().as_micros() as u64, Relaxed);
        self.wall_ms.store(self.clock.wall_ms(), Relaxed);
        if self.wake_next.swap(false, Relaxed) {
            self.supervisor.notify_one();
        }
    }
    pub fn at(&self) -> Instant {
        self.start + Duration::from_micros(self.at_us.load(Relaxed))
    }
    pub fn wall_ms(&self) -> u64 {
        self.wall_ms.load(Relaxed)
    }
}

/// Cuts the incoming bytes into frames.
pub(crate) struct FrameReader {
    io: ReadHalf<TlsIo>,
    buf: BytesMut,
    pub heard: Arc<LastHeard>,
}

impl FrameReader {
    pub async fn next(&mut self) -> io::Result<Bytes> {
        loop {
            let mut need = 16 << 10;
            if let Some(head) = self.buf.first_chunk::<4>() {
                let len = u32::from_be_bytes(*head) as usize;
                // Checked before any memory is set aside for it.
                if len > wire::MAX_FRAME {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "frame too large",
                    ));
                }
                if self.buf.len() >= 4 + len {
                    self.buf.advance(4);
                    return Ok(self.buf.split_to(len).freeze());
                }
                need = 4 + len - self.buf.len();
            }
            self.buf.reserve(need);
            if self.io.read_buf(&mut self.buf).await? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.heard.mark();
        }
    }

    pub async fn hello(&mut self) -> io::Result<wire::Hello> {
        match wire::decode(self.next().await?)? {
            Some(Msg::Hello(h)) => Ok(h),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "expected a greeting",
            )),
        }
    }
}

pub(crate) fn split(io: TlsIo, heard: Arc<LastHeard>) -> (FrameReader, WriteHalf<TlsIo>) {
    let (r, w) = tokio::io::split(io);
    (
        FrameReader {
            io: r,
            buf: BytesMut::new(),
            heard,
        },
        w,
    )
}

/// A `Chunk` frame around `data` without copying it.
pub(crate) fn chunk(offset: u64, data: Bytes) -> [Bytes; 2] {
    use prost::encoding::{WireType, encode_key, encode_varint, encoded_len_varint, key_len};
    let field = |v: u64| {
        if v == 0 {
            0
        } else {
            key_len(1) + encoded_len_varint(v)
        }
    };
    let inner = field(offset) + key_len(2) + encoded_len_varint(data.len() as u64) + data.len();
    let frame = key_len(4) + encoded_len_varint(inner as u64) + inner;
    let mut head = BytesMut::with_capacity(32);
    head.put_u32(frame as u32);
    encode_key(4, WireType::LengthDelimited, &mut head);
    encode_varint(inner as u64, &mut head);
    if offset != 0 {
        encode_key(1, WireType::Varint, &mut head);
        encode_varint(offset, &mut head);
    }
    encode_key(2, WireType::LengthDelimited, &mut head);
    encode_varint(data.len() as u64, &mut head);
    [head.freeze(), data]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_made_by_hand_match_the_real_encoder() {
        for offset in [0, 1, 127, 128, 131_072, 50 << 20] {
            for len in [1, 100, 127, 128, wire::CHUNK] {
                let data = Bytes::from(vec![7; len]);
                let [head, body] = chunk(offset, data.clone());
                let real = wire::encode(Msg::Chunk(wire::Chunk { offset, data }));
                assert_eq!([&head[..], &body[..]].concat(), real);
            }
        }
    }
}
