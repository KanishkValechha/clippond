//! For tests only: a network in memory, traffic that goes wrong on request, a
//! clock that follows tokio's, and connections made with borrowed keys.

use crate::{
    clock::Clock,
    identity::{DeviceId, Identity},
    link::Latch,
    lock,
    members::Members,
    net::{BoxFuture, BoxIo, Listener, Net, PathAddr, PathClass, classify},
    store::Store,
    tls::{Tls, Trust, server_name},
    wire,
};
use bytes::Bytes;
use std::{
    collections::HashMap,
    io,
    net::{IpAddr, SocketAddr},
    path::Path,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{mpsc, watch},
    time::{Instant, sleep, sleep_until},
};

/// Follows tokio's clock, so pausing that one pauses this one.
pub struct TestClock {
    /// How wrong this device's idea of the time is.
    skew_ms: i64,
    slept_ms: AtomicU64,
}

impl TestClock {
    pub fn new(skew_ms: i64) -> Arc<Self> {
        Arc::new(Self {
            skew_ms,
            slept_ms: AtomicU64::new(0),
        })
    }
    /// The computer was asleep for a while. Timers did not run.
    pub fn slept(&self, d: Duration) {
        self.slept_ms.fetch_add(d.as_millis() as u64, Relaxed);
    }
}

impl Clock for TestClock {
    fn wall_ms(&self) -> u64 {
        (1_790_000_000_000 + self.boot_ms()).saturating_add_signed(self.skew_ms)
    }
    fn boot_ms(&self) -> u64 {
        // A paused clock stops when its test begins. If the disk was slow, that
        // was a while ago, so start well before it or this one would stand still
        // until the paused one had caught up.
        static START: OnceLock<std::time::Instant> = OnceLock::new();
        let start = *START.get_or_init(|| {
            let now = std::time::Instant::now();
            now.checked_sub(Duration::from_secs(60)).unwrap_or(now)
        });
        let awake = Instant::now().into_std().saturating_duration_since(start);
        1_000_000 + awake.as_millis() as u64 + self.slept_ms.load(Relaxed)
    }
}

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

/// A whole network in memory. Clones share it.
#[derive(Clone, Default)]
pub struct MemNet(Arc<Mutex<World>>);

#[derive(Default)]
struct World {
    hosts: Vec<Arc<HostState>>,
    routes: HashMap<(IpAddr, IpAddr), Arc<Shaper>>,
    listeners: HashMap<SocketAddr, mpsc::UnboundedSender<(BoxIo, SocketAddr)>>,
    ports: u16,
}

struct HostState {
    ips: Vec<IpAddr>,
    dials: AtomicU64,
    /// Those that have led to nothing so far.
    dialling: AtomicU64,
    off: Latch,
    /// Asking for its own addresses fails.
    lost: AtomicBool,
}

/// One computer on a [`MemNet`].
pub struct MemHost {
    net: MemNet,
    me: Arc<HostState>,
}

fn class_of(ip: IpAddr) -> PathClass {
    classify("mem", ip).unwrap_or(PathClass::Lan)
}

impl MemNet {
    /// Addresses in Tailscale's range, such as 100.64.0.1, form the VPN.
    pub fn host(&self, ips: &[&str]) -> Arc<MemHost> {
        let ips = ips.iter().map(|i| i.parse().expect("an address")).collect();
        let me = Arc::new(HostState {
            ips,
            dials: AtomicU64::new(0),
            dialling: AtomicU64::new(0),
            off: Latch::new(),
            lost: AtomicBool::new(false),
        });
        lock(&self.0).hosts.push(me.clone());
        Arc::new(MemHost {
            net: self.clone(),
            me,
        })
    }

    /// The route between two addresses, whichever dials.
    pub fn route(&self, a: &str, b: &str) -> Arc<Shaper> {
        self.between(
            a.parse().expect("an address"),
            b.parse().expect("an address"),
        )
    }

    fn between(&self, a: IpAddr, b: IpAddr) -> Arc<Shaper> {
        lock(&self.0)
            .routes
            .entry((a.min(b), a.max(b)))
            .or_insert_with(Shaper::new)
            .clone()
    }
}

impl MemHost {
    /// Every route from here to a computer already on the network.
    pub fn routes(&self) -> Vec<Arc<Shaper>> {
        let others: Vec<_> = {
            let w = lock(&self.net.0);
            let others = w.hosts.iter().filter(|h| !Arc::ptr_eq(h, &self.me));
            others.flat_map(|h| h.ips.clone()).collect()
        };
        let mut out = Vec::new();
        for a in &self.me.ips {
            for b in others.iter().filter(|b| class_of(**b) == class_of(*a)) {
                out.push(self.net.between(*a, *b));
            }
        }
        out
    }
    pub fn set_mode(&self, mode: Mode) {
        for r in self.routes() {
            r.set_mode(mode);
        }
    }

    /// Whether the system refuses to list this computer's addresses.
    pub fn set_lost(&self, lost: bool) {
        self.me.lost.store(lost, Relaxed);
    }

    /// How many times this computer has tried to connect to another.
    pub fn dials(&self) -> u64 {
        self.me.dials.load(Relaxed)
    }

    /// How many attempts have neither succeeded nor failed yet.
    pub fn dialling(&self) -> u64 {
        self.me.dialling.load(Relaxed)
    }

    /// The process or the computer dies. Its connections close, and whatever
    /// still runs in this test can reach nobody.
    pub fn power_off(&self) {
        self.me.off.set();
        lock(&self.net.0)
            .listeners
            .retain(|a, _| !self.me.ips.contains(&a.ip()));
    }
}

impl Net for MemHost {
    fn dial(&self, to: SocketAddr) -> BoxFuture<'_, io::Result<BoxIo>> {
        Box::pin(async move {
            struct Under<'a>(&'a AtomicU64);
            impl Drop for Under<'_> {
                fn drop(&mut self) {
                    self.0.fetch_sub(1, Relaxed);
                }
            }
            self.me.dials.fetch_add(1, Relaxed);
            self.me.dialling.fetch_add(1, Relaxed);
            let _under_way = Under(&self.me.dialling);
            let refused = || io::Error::from(io::ErrorKind::ConnectionRefused);
            let from = self
                .me
                .ips
                .iter()
                .find(|i| class_of(**i) == class_of(to.ip()));
            let from = *from.ok_or_else(|| io::Error::from(io::ErrorKind::HostUnreachable))?;
            if self.me.off.is_set() {
                return Err(io::ErrorKind::NetworkDown.into());
            }
            let there = lock(&self.net.0)
                .hosts
                .iter()
                .rev()
                .find(|h| h.ips.contains(&to.ip()))
                .cloned();
            let route = self.net.between(from, to.ip());
            // An address nobody has never answers, and nor does a dead route.
            let Some(there) = there.filter(|_| route.mode() != Mode::Dropping) else {
                return std::future::pending().await;
            };
            sleep(route.delay() * 2).await;
            if route.mode() == Mode::Down {
                return Err(refused());
            }
            let port = {
                let mut w = lock(&self.net.0);
                w.ports = w.ports.wrapping_add(1);
                40_000 + w.ports % 20_000
            };
            let listener = lock(&self.net.0)
                .listeners
                .get(&to)
                .cloned()
                .ok_or_else(refused)?;
            let (mine, a) = tokio::io::duplex(256 << 10);
            let (theirs, b) = tokio::io::duplex(256 << 10);
            listener
                .send((Box::new(theirs), (from, port).into()))
                .map_err(|_| refused())?;
            let here = self.me.clone();
            tokio::spawn(async move {
                tokio::select! {
                    () = route.join(a, b) => {}
                    () = here.off.wait() => {}
                    () = there.off.wait() => {}
                }
            });
            Ok(Box::new(mine) as BoxIo)
        })
    }

    fn listen(&self, addr: SocketAddr) -> BoxFuture<'_, io::Result<Box<dyn Listener>>> {
        Box::pin(async move {
            let mut w = lock(&self.net.0);
            // A closed listener gives its port back.
            w.listeners.retain(|_, l| !l.is_closed());
            let port = if addr.port() == 0 {
                w.ports = w.ports.wrapping_add(1);
                20_000 + w.ports % 20_000
            } else {
                addr.port()
            };
            let on: Vec<SocketAddr> = self
                .me
                .ips
                .iter()
                .filter(|i| addr.ip().is_unspecified() || **i == addr.ip())
                .map(|i| (*i, port).into())
                .collect();
            if on.iter().any(|a| w.listeners.contains_key(a)) {
                return Err(io::ErrorKind::AddrInUse.into());
            }
            let (tx, rx) = mpsc::unbounded_channel();
            for a in on {
                w.listeners.insert(a, tx.clone());
            }
            Ok(Box::new(MemListener { rx, port }) as Box<dyn Listener>)
        })
    }

    fn local_addrs(&self, port: u16) -> io::Result<Vec<PathAddr>> {
        if self.me.lost.load(Relaxed) {
            return Err(io::Error::other("no list"));
        }
        let one = |ip: &IpAddr| PathAddr {
            class: class_of(*ip),
            addr: (*ip, port).into(),
        };
        Ok(self.me.ips.iter().map(one).collect())
    }
}

struct MemListener {
    rx: mpsc::UnboundedReceiver<(BoxIo, SocketAddr)>,
    port: u16,
}

impl Listener for MemListener {
    fn accept(&mut self) -> BoxFuture<'_, io::Result<(BoxIo, SocketAddr)>> {
        Box::pin(async move {
            match self.rx.recv().await {
                Some(c) => Ok(c),
                // The computer is off.
                None => std::future::pending().await,
            }
        })
    }
    fn port(&self) -> u16 {
        self.port
    }
}

/// Writes profiles that already trust each other, as if paired by hand.
/// Addresses are where each device can be found.
pub fn introduce(profiles: &[(&Path, &str, Vec<PathAddr>)]) -> io::Result<Vec<DeviceId>> {
    let mut ids = Vec::new();
    for (dir, ..) in profiles {
        ids.push(Identity::load_or_create(&Store::open(dir)?.key_path())?.id);
    }
    for (i, (dir, ..)) in profiles.iter().enumerate() {
        let mut m = Members::default();
        for (j, (_, name, addrs)) in profiles.iter().enumerate() {
            if i != j {
                let info = wire::PairInfo {
                    name: name.to_string(),
                    platform: "test".into(),
                    addrs: addrs.iter().map(PathAddr::to_string).collect(),
                    discovery_id: format!("id-of-{name}"),
                    your_epoch: 1,
                };
                m.pair(ids[j], &info);
            }
        }
        Store::open(dir)?.save("devices.json", &m)?;
    }
    Ok(ids)
}

fn forged(cert: &Identity, key: &Identity, trust: &[DeviceId]) -> Tls {
    let trusted = Trust::default();
    trusted.set(trust.iter().copied());
    Tls::with_key(cert.cert.clone(), key.private_key(), Arc::new(trusted))
}

/// Dials as the owner of `cert`, but signs with `key`.
pub async fn connect_as(
    io: BoxIo,
    cert: &Identity,
    key: &Identity,
    to: DeviceId,
) -> io::Result<tokio_rustls::TlsStream<BoxIo>> {
    let config = forged(cert, key, &[]).client_sync(to);
    let c = tokio_rustls::TlsConnector::from(config)
        .connect(server_name(), io)
        .await?;
    Ok(c.into())
}

/// Answers as the owner of `cert`, but signs with `key`.
pub async fn accept_as(
    io: BoxIo,
    cert: &Identity,
    key: &Identity,
    from: DeviceId,
) -> io::Result<tokio_rustls::TlsStream<BoxIo>> {
    let config = forged(cert, key, &[from]).server_sync;
    Ok(tokio_rustls::TlsAcceptor::from(config)
        .accept(io)
        .await?
        .into())
}
