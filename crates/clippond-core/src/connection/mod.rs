//! One proven connection to a device: sending without a task hop, and proof of
//! life. What comes in is cut into messages in `frames`.

mod frames;

pub(crate) use frames::{FrameReader, LastHeard, chunk, split};

use crate::{
    latch::Latch,
    lock,
    net::{BoxIo, PathClass},
    wire::{self, Msg},
};
use bytes::{Buf, Bytes};
use std::{
    collections::VecDeque,
    future::poll_fn,
    io::{self, IoSlice},
    net::{IpAddr, SocketAddr},
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    task::{Context, Poll, Waker, ready},
    time::Duration,
};
use tokio::{
    io::{AsyncWrite, WriteHalf},
    sync::Notify,
    time::Instant,
};

pub(crate) type TlsIo = tokio_rustls::TlsStream<BoxIo>;

/// A peer that asks for more than this without reading the answers is cut off.
const MAX_QUEUED: usize = 8 << 20;
/// How much of a large clip may wait here, so that a newer one can overtake.
const LOW_WATER: usize = 2 * wire::CHUNK;

/// A connection whose other side has proved who it is and greeted us.
pub(crate) struct Greeted {
    pub frames: FrameReader,
    pub out: WriteHalf<TlsIo>,
    pub theirs: wire::Hello,
    /// We have sent our own greeting.
    pub we_greeted: bool,
    pub class: PathClass,
    /// The address, when we opened it.
    pub dialled: Option<SocketAddr>,
    /// Where the other side is, as seen from here.
    pub remote_ip: IpAddr,
    /// `Core::suspensions` when this connection began.
    pub suspensions: u64,
}

struct Outbox {
    io: WriteHalf<TlsIo>,
    queue: VecDeque<Bytes>,
    queued: usize,
    /// Wakes the connection's own task, which finishes what a caller could not.
    waker: Waker,
    unflushed: bool,
    finishing: bool,
    shut: bool,
}

impl Outbox {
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

struct SentPing {
    nonce: u64,
    at: Instant,
    limit: Duration,
}

#[derive(Default)]
struct Pings {
    last: u64,
    unanswered: VecDeque<SentPing>,
    rtt_us: Option<u64>,
}

pub(crate) struct Connection {
    pub id: u64,
    pub class: PathClass,
    pub bulk: bool,
    pub dialled: Option<SocketAddr>,
    pub remote_ip: IpAddr,
    pub since: Instant,
    pub suspensions: u64,
    /// Which run of the other side's program it belongs to.
    pub session: u64,
    pub heard: Arc<LastHeard>,
    /// A large clip has come in whole, and isn't with the clipboard yet.
    pub is_checking: AtomicBool,
    outbox: Mutex<Outbox>,
    drained: Notify,
    pings: Mutex<Pings>,
    closed: Latch,
    finishing: Latch,
    pub ended: Latch,
}

impl Connection {
    pub fn new(id: u64, bulk: bool, g: Greeted) -> (Arc<Self>, FrameReader) {
        let conn = Self {
            id,
            class: g.class,
            bulk,
            dialled: g.dialled,
            remote_ip: g.remote_ip,
            since: Instant::now(),
            suspensions: g.suspensions,
            session: g.theirs.session,
            heard: g.frames.heard.clone(),
            is_checking: AtomicBool::new(false),
            outbox: Mutex::new(Outbox {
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
        (Arc::new(conn), g.frames)
    }

    /// Writes straight to the socket from the calling thread. Whatever does
    /// not fit is left for the connection's own task. Never blocks.
    pub fn send(&self, frames: impl IntoIterator<Item = Bytes>) {
        if self.closed.is_set() {
            return;
        }
        let mut o = lock(&self.outbox);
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

    fn drain(&self, o: &mut Outbox) {
        let waker = o.waker.clone();
        if let Poll::Ready(Err(_)) = o.poll_drain(&mut Context::from_waker(&waker)) {
            self.close();
        }
        if o.queued < LOW_WATER {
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
        let mut o = lock(&self.outbox);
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
    pub async fn wait_for_room(&self) -> bool {
        loop {
            let mut wait = std::pin::pin!(self.drained.notified());
            wait.as_mut().enable();
            if !self.is_open() {
                return false;
            }
            if lock(&self.outbox).queued < LOW_WATER {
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
            let mut o = lock(&self.outbox);
            if !o.waker.will_wake(cx.waker()) {
                o.waker = cx.waker().clone();
            }
            if let Poll::Ready(Err(_)) = o.poll_drain(cx) {
                return Poll::Ready(());
            }
            if o.queued < LOW_WATER {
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
            p.unanswered.push_back(SentPing {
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
    pub fn unanswered_since(&self) -> Option<(Instant, Duration)> {
        let p = lock(&self.pings);
        let limit = p.unanswered.iter().map(|s| s.limit).min()?;
        Some((p.unanswered[0].at.max(self.heard.at()), limit))
    }

    pub fn silent_for(&self, now: Instant) -> Option<Duration> {
        self.unanswered_since()
            .map(|(since, _)| now.saturating_duration_since(since))
    }

    /// Asks to be told as soon as anything arrives.
    pub fn wake_when_heard(&self) {
        self.heard.wake_next.store(true, Relaxed);
    }
}
