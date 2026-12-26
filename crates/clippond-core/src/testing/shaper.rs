//! Traffic that is slow, stuck or lost on request.

use crate::{latch::Latch, lock};
use bytes::Bytes;
use std::{
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{mpsc, watch},
    time::{Instant, sleep_until},
};

/// What a route does with traffic.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Open,
    /// Accepts connections and data, and forwards nothing until reopened.
    Frozen,
    /// Swallows everything and tells nobody. A connection that lost bytes this
    /// way stays dead, as a gap in its data can't be repaired.
    Dropping,
    /// Closes every connection and refuses new ones.
    Down,
}

#[derive(Clone, Copy)]
struct Weather {
    mode: Mode,
    cuts: u64,
}

/// Decides what happens to the traffic between any two streams.
pub struct Shaper {
    weather: watch::Sender<Weather>,
    delay: Mutex<Duration>,
    bits_per_second: Mutex<Option<u64>>,
    /// When the shared line is free again.
    line_free: Mutex<Instant>,
    wires: Mutex<Vec<Arc<Wire>>>,
}

/// One connection through a shaper.
struct Wire {
    carried: AtomicU64,
    frozen: Latch,
}

/// Small enough that connections sharing a slow line take turns.
const QUANTUM: usize = 16 << 10;

impl Shaper {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            weather: watch::Sender::new(Weather {
                mode: Mode::Open,
                cuts: 0,
            }),
            delay: Mutex::new(Duration::ZERO),
            bits_per_second: Mutex::new(None),
            line_free: Mutex::new(Instant::now()),
            wires: Mutex::default(),
        })
    }

    pub fn set_mode(&self, mode: Mode) {
        self.weather.send_modify(|w| w.mode = mode);
    }
    pub fn mode(&self) -> Mode {
        self.weather.borrow().mode
    }
    /// Closes every connection. New ones may be made at once.
    pub fn cut(&self) {
        self.weather.send_modify(|w| w.cuts += 1);
    }
    /// In each direction, so a round trip takes twice this.
    pub fn set_delay(&self, d: Duration) {
        *lock(&self.delay) = d;
    }
    pub fn delay(&self) -> Duration {
        *lock(&self.delay)
    }
    /// Shared by every connection and both directions.
    pub fn set_rate(&self, bits_per_second: Option<u64>) {
        *lock(&self.bits_per_second) = bits_per_second;
    }

    /// How many connections are open now.
    pub fn connections(&self) -> usize {
        lock(&self.wires).len()
    }
    /// Bytes that the open connections have carried, both ways.
    pub fn carried(&self) -> u64 {
        lock(&self.wires)
            .iter()
            .map(|w| w.carried.load(Relaxed))
            .sum()
    }
    /// Freezes for good the one connection that has carried the most.
    pub fn freeze_busiest(&self) {
        if let Some(w) = lock(&self.wires)
            .iter()
            .max_by_key(|w| w.carried.load(Relaxed))
        {
            w.frozen.set();
        }
    }

    /// Forwards both ways until both sides finish or the route is cut.
    pub async fn join(
        &self,
        a: impl AsyncRead + AsyncWrite + Unpin,
        b: impl AsyncRead + AsyncWrite + Unpin,
    ) {
        let cuts = self.weather.borrow().cuts;
        let mut weather = self.weather.subscribe();
        let (ar, aw) = tokio::io::split(a);
        let (br, bw) = tokio::io::split(b);
        let wire = Arc::new(Wire {
            carried: AtomicU64::new(0),
            frozen: Latch::new(),
        });
        lock(&self.wires).push(wire.clone());
        struct Gone<'a>(&'a Shaper, &'a Arc<Wire>);
        impl Drop for Gone<'_> {
            fn drop(&mut self) {
                lock(&self.0.wires).retain(|w| !Arc::ptr_eq(w, self.1));
            }
        }
        let _gone = Gone(self, &wire);
        let both = async { tokio::try_join!(self.pump(&wire, ar, bw), self.pump(&wire, br, aw)) };
        tokio::select! {
            _ = both => {}
            _ = weather.wait_for(|w| w.cuts != cuts || w.mode == Mode::Down) => {}
        }
    }

    async fn pump(
        &self,
        wire: &Wire,
        mut from: impl AsyncRead + Unpin,
        mut to: impl AsyncWrite + Unpin,
    ) -> io::Result<()> {
        // Holds what is on its way when there is a delay.
        let (tx, mut rx) = mpsc::channel::<(Instant, Bytes)>(64);
        let lost = AtomicBool::new(false);
        let read = async {
            let tx = tx;
            let mut buf = vec![0; QUANTUM];
            loop {
                let n = from.read(&mut buf).await?;
                if n == 0 {
                    return io::Result::Ok(());
                }
                wire.carried.fetch_add(n as u64, Relaxed);
                if wire.frozen.is_set() {
                    std::future::pending::<()>().await;
                }
                if self.loses(&lost).await {
                    continue;
                }
                if let Some(at) = self.reserve(n) {
                    sleep_until(at).await;
                }
                let piece = Bytes::copy_from_slice(&buf[..n]);
                if tx
                    .send((Instant::now() + self.delay(), piece))
                    .await
                    .is_err()
                {
                    return Ok(());
                }
            }
        };
        let write = async {
            while let Some((at, piece)) = rx.recv().await {
                if at > Instant::now() {
                    sleep_until(at).await;
                }
                if !self.loses(&lost).await {
                    to.write_all(&piece).await?;
                    to.flush().await?;
                }
            }
            // Nobody hears a goodbye that was swallowed.
            if !self.loses(&lost).await {
                to.shutdown().await?;
            }
            io::Result::Ok(())
        };
        tokio::try_join!(read, write).map(|_| ())
    }

    /// Waits while frozen. True if this data disappears.
    async fn loses(&self, lost: &AtomicBool) -> bool {
        if self.mode() == Mode::Frozen {
            let mut w = self.weather.subscribe();
            let _ = w.wait_for(|w| w.mode != Mode::Frozen).await;
        }
        if self.mode() == Mode::Dropping {
            lost.store(true, Relaxed);
        }
        lost.load(Relaxed)
    }

    fn reserve(&self, bytes: usize) -> Option<Instant> {
        let rate = (*lock(&self.bits_per_second))?;
        let takes = Duration::from_secs_f64(bytes as f64 * 8.0 / rate as f64);
        let mut free = lock(&self.line_free);
        // Real timers wake up late. What that cost is made up for, or the line
        // would be a third slower than asked.
        let slack = Duration::from_millis(10);
        *free = (*free).max(Instant::now() - slack) + takes;
        Some(*free)
    }
}
