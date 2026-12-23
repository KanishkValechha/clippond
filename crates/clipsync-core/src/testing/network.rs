//! A network in memory.

use super::shaper::{Mode, Shaper};
use crate::{
    latch::Latch,
    lock,
    net::{BoxFuture, BoxIo, Listener, Net, PathAddr, PathClass, classify},
};
use std::{
    collections::HashMap,
    io,
    net::{IpAddr, SocketAddr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
};
use tokio::{sync::mpsc, time::sleep};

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
