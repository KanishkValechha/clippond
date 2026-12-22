//! One proven connection to a device: framing, sending without a task hop,
//! and proof of life.

use crate::{
    clip::{ClipMeta, Stamp},
    clock::Clock,
    lock,
    net::{BoxIo, PathClass},
    wire::{self, AckKind, Msg, Refusal},
};
use bytes::{Buf, BufMut, Bytes, BytesMut};
use clipsync_clipboard::ClipId;
use std::{
    collections::VecDeque,
    future::poll_fn,
    io::{self, IoSlice},
    net::{IpAddr, SocketAddr},
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    task::{Context, Poll, Waker, ready},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWrite, ReadHalf, WriteHalf},
    sync::{Notify, Semaphore},
    time::Instant,
};

pub(crate) type TlsIo = tokio_rustls::TlsStream<BoxIo>;

/// A peer that asks for more than this without reading the answers is cut off.
const MAX_QUEUED: usize = 8 << 20;
/// How much of a large clip may wait here, so that a newer one can overtake.
const ROOM: usize = 2 * wire::CHUNK;

/// Set once, and waited for by any number of tasks.
pub(crate) struct Latch(Semaphore);

impl Latch {
    pub fn new() -> Self {
        Self(Semaphore::new(0))
    }
    pub fn set(&self) {
        self.0.close();
    }
    pub fn is_set(&self) -> bool {
        self.0.is_closed()
    }
    pub async fn wait(&self) {
        // Nothing ever adds a permit, so this ends only when closed.
        let _ = self.0.acquire().await;
    }
}

/// When the other side last sent anything, even part of a message.
pub(crate) struct Heard {
    start: Instant,
    at_us: AtomicU64,
    wall_ms: AtomicU64,
    clock: Arc<dyn Clock>,
    /// The user was told an answer is late, so the next byte matters.
    late: AtomicBool,
    supervisor: Arc<Notify>,
}

impl Heard {
    pub fn new(clock: Arc<dyn Clock>, supervisor: Arc<Notify>) -> Arc<Self> {
        Arc::new(Self {
            start: Instant::now(),
            at_us: AtomicU64::new(0),
            wall_ms: AtomicU64::new(clock.wall_ms()),
            clock,
            late: AtomicBool::new(false),
            supervisor,
        })
    }
    fn now(&self) {
        self.at_us
            .store(self.start.elapsed().as_micros() as u64, Relaxed);
        self.wall_ms.store(self.clock.wall_ms(), Relaxed);
        if self.late.swap(false, Relaxed) {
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
pub(crate) struct Frames {
    io: ReadHalf<TlsIo>,
    buf: BytesMut,
    pub heard: Arc<Heard>,
}

impl Frames {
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
            self.heard.now();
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

/// A connection whose other side has proved who it is and greeted us.
pub(crate) struct Greeted {
    pub frames: Frames,
    pub out: WriteHalf<TlsIo>,
    pub theirs: wire::Hello,
    /// We have sent our own greeting.
    pub greeted: bool,
    pub class: PathClass,
    /// The address, when we opened it.
    pub dialled: Option<SocketAddr>,
    /// Where the other side is, as seen from here.
    pub with: IpAddr,
    /// `Core::stops` when this connection began.
    pub stops: u64,
}

pub(crate) fn split(io: TlsIo, heard: Arc<Heard>) -> (Frames, WriteHalf<TlsIo>) {
    let (r, w) = tokio::io::split(io);
    (
        Frames {
            io: r,
            buf: BytesMut::new(),
            heard,
        },
        w,
    )
}

struct Out {
    io: WriteHalf<TlsIo>,
    queue: VecDeque<Bytes>,
    queued: usize,
    /// Wakes the connection's own task, which finishes what a caller could not.
    waker: Waker,
    unflushed: bool,
    finishing: bool,
    shut: bool,
}

impl Out {
    fn poll_drain(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        while !self.queue.is_empty() {
            let mut slices = [IoSlice::new(&[]); 16];
            let mut n = 0;
            for (s, b) in slices.iter_mut().zip(&self.queue) {
                *s = IoSlice::new(b);
                n += 1;
            }
            let mut sent = ready!(Pin::new(&mut self.io).poll_write_vectored(cx, &slices[..n]))?;
            if sent == 0 {
                return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
            }
            self.unflushed = true;
            self.queued -= sent;
            while sent > 0 {
                let front = self.queue.front_mut().expect("counted above");
                if sent < front.len() {
                    front.advance(sent);
                    break;
                }
                sent -= front.len();
                self.queue.pop_front();
            }
        }
        if self.unflushed {
            ready!(Pin::new(&mut self.io).poll_flush(cx))?;
            self.unflushed = false;
        }
        if self.finishing && !self.shut {
            ready!(Pin::new(&mut self.io).poll_shutdown(cx))?;
            self.shut = true;
        }
        Poll::Ready(Ok(()))
    }
}

struct Sent {
    nonce: u64,
    at: Instant,
    limit: Duration,
}

#[derive(Default)]
struct Pings {
    last: u64,
    unanswered: VecDeque<Sent>,
    rtt_us: Option<u64>,
}

/// What it takes to answer a clip.
#[derive(Clone)]
pub(crate) struct Receipt {
    pub link: Arc<Link>,
    pub id: ClipId,
    /// As it was sent. We may have taken it for an earlier one, but the sender
    /// only knows its own.
    pub stamp: Stamp,
}

impl Receipt {
    pub fn ack(&self, kind: AckKind, refusal: Refusal) -> Msg {
        Msg::Ack(wire::Ack {
            id: self.id.0.to_vec(),
            kind: kind as i32,
            refusal: refusal as i32,
            stamp_ms: self.stamp.ms,
            stamp_counter: self.stamp.counter,
        })
    }
}

/// A clip on its way in.
pub(crate) struct Incoming {
    pub meta: ClipMeta,
    pub receipt: Receipt,
    /// By our boot clock. It may take minutes to arrive.
    pub copied_at: u64,
    pub got: BytesMut,
    /// When the last of it came.
    pub at: Instant,
}

pub(crate) struct Link {
    pub id: u64,
    pub class: PathClass,
    pub bulk: bool,
    pub dialled: Option<SocketAddr>,
    pub with: IpAddr,
    pub since: Instant,
    pub stops: u64,
    /// Which run of the other side's program it belongs to.
    pub session: u64,
    pub heard: Arc<Heard>,
    out: Mutex<Out>,
    drained: Notify,
    pings: Mutex<Pings>,
    closed: Latch,
    finishing: Latch,
    pub ended: Latch,
}

impl Link {
    pub fn new(id: u64, bulk: bool, g: Greeted) -> (Arc<Self>, Frames) {
        let link = Self {
            id,
            class: g.class,
            bulk,
            dialled: g.dialled,
            with: g.with,
            since: Instant::now(),
            stops: g.stops,
            session: g.theirs.session,
            heard: g.frames.heard.clone(),
            out: Mutex::new(Out {
                io: g.out,
                queue: VecDeque::new(),
                queued: 0,
                waker: Waker::noop().clone(),
                unflushed: false,
                finishing: false,
                shut: false,
            }),
            drained: Notify::new(),
            pings: Mutex::default(),
            closed: Latch::new(),
            finishing: Latch::new(),
            ended: Latch::new(),
        };
        (Arc::new(link), g.frames)
    }

    /// Writes straight to the socket from the calling thread. Whatever does
    /// not fit is left for the connection's own task. Never blocks.
    pub fn send(&self, frames: impl IntoIterator<Item = Bytes>) {
        if self.closed.is_set() {
            return;
        }
        let mut o = lock(&self.out);
        if o.finishing {
            return;
        }
        for f in frames {
            o.queued += f.len();
            o.queue.push_back(f);
        }
        if o.queued > MAX_QUEUED {
            return self.close();
        }
        self.drain(&mut o);
    }

    fn drain(&self, o: &mut Out) {
        let waker = o.waker.clone();
        if let Poll::Ready(Err(_)) = o.poll_drain(&mut Context::from_waker(&waker)) {
            self.close();
        }
        if o.queued < ROOM {
            self.drained.notify_waiters();
        }
    }

    pub fn send_msg(&self, m: Msg) {
        self.send([wire::encode(m).freeze()]);
    }

    /// Says a last thing, then closes once the other side has hung up too.
    pub fn finish(&self, last: wire::Leaving) {
        self.send_msg(Msg::Goodbye(wire::Goodbye {
            reason: last as i32,
        }));
        let mut o = lock(&self.out);
        o.finishing = true;
        self.drain(&mut o);
        self.finishing.set();
    }

    pub fn close(&self) {
        self.closed.set();
    }
    /// We have said our last word. The other side may still be saying its own.
    pub fn is_finishing(&self) -> bool {
        self.finishing.is_set()
    }
    pub fn is_open(&self) -> bool {
        !self.closed.is_set() && !self.finishing.is_set()
    }

    /// Waits until little enough is queued to add more. False once closed.
    pub async fn room(&self) -> bool {
        loop {
            let mut wait = std::pin::pin!(self.drained.notified());
            wait.as_mut().enable();
            if !self.is_open() {
                return false;
            }
            if lock(&self.out).queued < ROOM {
                return true;
            }
            tokio::select! {
                () = wait => {}
                () = self.closed.wait() => return false,
                () = self.finishing.wait() => return false,
            }
        }
    }

    /// Runs beside the reader for as long as the connection lasts.
    pub async fn write_loop(&self, linger: Duration) {
        let write = poll_fn(|cx| {
            let mut o = lock(&self.out);
            if !o.waker.will_wake(cx.waker()) {
                o.waker = cx.waker().clone();
            }
            if let Poll::Ready(Err(_)) = o.poll_drain(cx) {
                return Poll::Ready(());
            }
            if o.queued < ROOM {
                self.drained.notify_waiters();
            }
            Poll::<()>::Pending
        });
        tokio::select! {
            () = write => {}
            () = self.closed.wait() => {}
            () = async {
                self.finishing.wait().await;
                tokio::time::sleep(linger).await;
            } => {}
        }
    }

    /// A ping to put in front of whatever needs an answer by `limit`.
    pub fn ping(
        &self,
        clock_ms: u64,
        clip: Option<wire::ClipState>,
        limit: Duration,
    ) -> (u64, Bytes) {
        let nonce = {
            let mut p = lock(&self.pings);
            p.last += 1;
            let nonce = p.last;
            p.unanswered.push_back(Sent {
                nonce,
                at: Instant::now(),
                limit,
            });
            nonce
        };
        (
            nonce,
            wire::encode(Msg::Ping(wire::Ping {
                nonce,
                clock_ms,
                clip,
            }))
            .freeze(),
        )
    }

    /// False if we never sent that ping.
    pub fn pong(&self, nonce: u64) -> bool {
        let now = Instant::now();
        let mut p = lock(&self.pings);
        if nonce > p.last {
            return false;
        }
        while p.unanswered.front().is_some_and(|s| s.nonce <= nonce) {
            let s = p.unanswered.pop_front().expect("just seen");
            if s.nonce == nonce {
                let us = (now - s.at).as_micros() as u64;
                p.rtt_us = Some(p.rtt_us.map_or(us, |old| (old * 7 + us) / 8));
            }
        }
        true
    }

    pub fn rtt_us(&self) -> Option<u64> {
        lock(&self.pings).rtt_us
    }

    /// The moment silence began after an unanswered ping, and how long it may
    /// last. Any byte counts as life, so a slow transfer is not a dead one.
    pub fn waiting(&self) -> Option<(Instant, Duration)> {
        let p = lock(&self.pings);
        let limit = p.unanswered.iter().map(|s| s.limit).min()?;
        Some((p.unanswered[0].at.max(self.heard.at()), limit))
    }

    pub fn silent_for(&self, now: Instant) -> Option<Duration> {
        self.waiting()
            .map(|(since, _)| now.saturating_duration_since(since))
    }

    /// Asks to be told as soon as anything arrives.
    pub fn mark_late(&self) {
        self.heard.late.store(true, Relaxed);
    }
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

    #[tokio::test]
    async fn a_latch_opens_once_for_everyone() {
        let l = Arc::new(Latch::new());
        let waiting = tokio::spawn({
            let l = l.clone();
            async move { l.wait().await }
        });
        tokio::task::yield_now().await;
        assert!(!l.is_set() && !waiting.is_finished());
        l.set();
        waiting.await.unwrap();
        l.wait().await;
    }
}
