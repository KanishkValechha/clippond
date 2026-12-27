//! Android's `ConnectivityManager` tells the app when the network changes. An
//! app may not ask the kernel, so the core's own watcher would fail for ever.

use clippond_core::net::{BoxFuture, BoxIo, Listener, Net, PathAddr, TcpNet};
use std::{io, net::SocketAddr};

#[derive(Default)]
pub struct AndroidNet(TcpNet);

impl Net for AndroidNet {
    fn dial(&self, addr: SocketAddr) -> BoxFuture<'_, io::Result<BoxIo>> {
        self.0.dial(addr)
    }
    fn listen(&self, addr: SocketAddr) -> BoxFuture<'_, io::Result<Box<dyn Listener>>> {
        self.0.listen(addr)
    }
    fn local_addrs(&self, port: u16) -> io::Result<Vec<PathAddr>> {
        self.0.local_addrs(port)
    }
}
