//! How bytes reach another device. The real network, or one in memory whose
//! faults a test controls.

use serde::{Deserialize, Serialize};
use std::{
    fmt,
    future::{Future, poll_fn},
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    pin::Pin,
    str::FromStr,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::{TcpListener, TcpStream},
    time::sleep,
};

/// Which kind of route an address belongs to. Decides only which connections
/// are spares for each other. The faster route is chosen by measuring.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PathClass {
    Lan,
    Vpn,
}

/// Written `192.168.1.4:48653` for the LAN and `vpn:100.64.1.2:48653` for a VPN.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct PathAddr {
    pub class: PathClass,
    pub addr: SocketAddr,
}

impl PathAddr {
    pub fn lan(addr: SocketAddr) -> Self {
        Self {
            class: PathClass::Lan,
            addr,
        }
    }
    pub fn vpn(addr: SocketAddr) -> Self {
        Self {
            class: PathClass::Vpn,
            addr,
        }
    }
}
impl fmt::Display for PathAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.class {
            PathClass::Lan => write!(f, "{}", self.addr),
            PathClass::Vpn => write!(f, "vpn:{}", self.addr),
        }
    }
}
impl FromStr for PathAddr {
    type Err = std::net::AddrParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.strip_prefix("vpn:") {
            Some(a) => a.parse().map(Self::vpn),
            None => s.parse().map(Self::lan),
        }
    }
}
impl From<PathAddr> for String {
    fn from(a: PathAddr) -> Self {
        a.to_string()
    }
}
impl TryFrom<String> for PathAddr {
    type Error = std::net::AddrParseError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

pub trait Io: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Io for T {}
pub type BoxIo = Box<dyn Io>;
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait Net: Send + Sync {
    fn dial(&self, addr: SocketAddr) -> BoxFuture<'_, io::Result<BoxIo>>;
    /// Port 0 picks any free port.
    fn listen(&self, addr: SocketAddr) -> BoxFuture<'_, io::Result<Box<dyn Listener>>>;
    /// This machine's addresses that another device might reach.
    fn local_addrs(&self, port: u16) -> io::Result<Vec<PathAddr>>;
    /// Resolves when this machine's addresses may have changed. A network that
    /// can't tell never does.
    fn changed(&self) -> BoxFuture<'_, ()> {
        Box::pin(std::future::pending())
    }
}

pub trait Listener: Send {
    fn accept(&mut self) -> BoxFuture<'_, io::Result<(BoxIo, SocketAddr)>>;
    fn port(&self) -> u16;
}

/// The real network.
#[derive(Default)]
pub struct TcpNet {
    watcher: tokio::sync::Mutex<Option<if_watch::tokio::IfWatcher>>,
}

/// Tells when an interface changes. The real one, or one that fails in a test.
trait Watcher: Sized {
    fn start() -> io::Result<Self>;
    fn poll(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>>;
}

impl Watcher for if_watch::tokio::IfWatcher {
    fn start() -> io::Result<Self> {
        Self::new()
    }
    fn poll(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll_if_event(cx).map_ok(|_| ())
    }
}

/// Resolves when something changed, or may have while nobody watched.
async fn next_change<W: Watcher>(slot: &mut Option<W>) {
    const RETRY: Duration = Duration::from_secs(5);
    let mut missed = false;
    loop {
        if let Some(w) = slot {
            if poll_fn(|cx| w.poll(cx)).await.is_ok() {
                return;
            }
            *slot = None;
            missed = true;
            sleep(RETRY).await;
        }
        match W::start() {
            Ok(mut w) => {
                // It begins by listing what is already there.
                poll_fn(|cx| {
                    while let Poll::Ready(Ok(())) = w.poll(cx) {}
                    Poll::Ready(())
                })
                .await;
                *slot = Some(w);
                if missed {
                    return;
                }
            }
            Err(_) => {
                missed = true;
                sleep(RETRY).await;
            }
        }
    }
}

impl Net for TcpNet {
    fn dial(&self, addr: SocketAddr) -> BoxFuture<'_, io::Result<BoxIo>> {
        Box::pin(async move {
            let s = TcpStream::connect(addr).await?;
            s.set_nodelay(true)?;
            Ok(Box::new(s) as BoxIo)
        })
    }

    fn listen(&self, addr: SocketAddr) -> BoxFuture<'_, io::Result<Box<dyn Listener>>> {
        Box::pin(async move {
            let l = match bind(addr) {
                // IPv6 can be switched off altogether.
                Err(e) if addr.is_ipv6() && e.kind() != io::ErrorKind::AddrInUse => {
                    if !addr.ip().is_unspecified() {
                        return Err(e);
                    }
                    bind((Ipv4Addr::UNSPECIFIED, addr.port()).into())?
                }
                r => r?,
            };
            let port = l.local_addr()?.port();
            Ok(Box::new(TcpAccept { l, port }) as Box<dyn Listener>)
        })
    }

    fn local_addrs(&self, port: u16) -> io::Result<Vec<PathAddr>> {
        let mut out: Vec<_> = if_addrs::get_if_addrs()?
            .into_iter()
            .filter_map(|i| {
                let ip = i.ip();
                let class = classify(&i.name, ip)?;
                Some(PathAddr {
                    class,
                    addr: (ip, port).into(),
                })
            })
            .collect();
        // Peers keep only so many, and IPv6 can bring a lot of temporary ones.
        out.sort_by_key(|a| (a.addr.is_ipv6(), *a));
        out.dedup();
        Ok(out)
    }

    fn changed(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move { next_change(&mut *self.watcher.lock().await).await })
    }
}

/// macOS gives an app started by launchd 256 files at first. Many devices away
/// at once, each dialled at every address it ever had, can need more. Then not
/// even the clipboard's helper could be started. Call once, at the start.
#[cfg(unix)]
pub fn allow_many_connections() {
    // 64 devices with 16 addresses each, dialled three times over on a LAN and a
    // VPN, and the callers. The system refuses more than 10240.
    const ENOUGH: libc::rlim_t = 8192;
    let mut l = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `l` is valid for both calls. If either fails, nothing changes.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut l) == 0 && l.rlim_cur < ENOUGH {
            l.rlim_cur = ENOUGH.min(l.rlim_max);
            libc::setrlimit(libc::RLIMIT_NOFILE, &l);
        }
    }
}

fn bind(addr: SocketAddr) -> io::Result<TcpListener> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(Domain::for_address(addr), Type::STREAM, Some(Protocol::TCP))?;
    if addr.is_ipv6() {
        s.set_only_v6(false)?;
    }
    // Lets a restarted app have its old port back at once. On Windows the same
    // option would let two programs share the port.
    #[cfg(unix)]
    s.set_reuse_address(true)?;
    s.set_nonblocking(true)?;
    s.bind(&addr.into())?;
    s.listen(128)?;
    TcpListener::from_std(s.into())
}

struct TcpAccept {
    l: TcpListener,
    port: u16,
}

impl Listener for TcpAccept {
    fn accept(&mut self) -> BoxFuture<'_, io::Result<(BoxIo, SocketAddr)>> {
        Box::pin(async move {
            let (s, from) = self.l.accept().await?;
            // The other side may have hung up already, which the next read shows.
            let _ = s.set_nodelay(true);
            // An IPv4 caller on a dual-stack socket looks like IPv6.
            Ok((
                Box::new(s) as BoxIo,
                (from.ip().to_canonical(), from.port()).into(),
            ))
        })
    }
    fn port(&self) -> u16 {
        self.port
    }
}

/// Whether an address could belong to another device. Others tell us where they
/// are, and must not be able to point us at this computer or at everybody.
pub(crate) fn is_elsewhere(ip: IpAddr) -> bool {
    let ip = ip.to_canonical();
    let special = match ip {
        IpAddr::V4(a) => a.is_link_local() || a.is_broadcast() || a.octets()[0] == 0,
        IpAddr::V6(a) => a.is_unicast_link_local(),
    };
    !(special || ip.is_loopback() || ip.is_unspecified() || ip.is_multicast())
}

/// None for addresses no other device could use.
pub(crate) fn classify(interface: &str, ip: IpAddr) -> Option<PathClass> {
    if !is_elsewhere(ip) {
        return None;
    }
    // Tailscale's own ranges, whatever the interface is called.
    let tailscale = match ip {
        IpAddr::V4(a) => {
            let [x, y, ..] = a.octets();
            x == 100 && (64..128).contains(&y)
        }
        IpAddr::V6(a) => a.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    };
    const TUNNELS: [&str; 8] = [
        "utun",
        "tun",
        "tap",
        "wg",
        "ppp",
        "ipsec",
        "tailscale",
        "zt",
    ];
    let tunnel = TUNNELS.iter().any(|t| interface.starts_with(t));
    Some(if tailscale || tunnel {
        PathClass::Vpn
    } else {
        PathClass::Lan
    })
}

#[cfg(test)]
mod tests;
