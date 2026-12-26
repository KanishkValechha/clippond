//! Listening for other devices, and deciding who gets in.

use super::{Core, pairing::Joiner};
use crate::{
    caller_limits::Permit,
    connection::{self, Greeted},
    lock,
    net::{BoxIo, Listener, PathClass},
    tls,
    wire::{self, Msg},
};
use std::{
    io,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::{sleep, timeout},
};
use tokio_rustls::LazyConfigAcceptor;

impl Core {
    pub(super) async fn bind(&self) -> io::Result<Box<dyn Listener>> {
        // The others remember the port, so a new one is the last resort.
        let saved = lock(&self.settings).port;
        let mut tries = vec![self.listen.port(), saved, 0];
        if tries[0] == 0 {
            tries.remove(0);
        }
        let mut last = io::Error::other("no port to try");
        for port in tries {
            match self.net.listen((self.listen.ip(), port).into()).await {
                Ok(l) => return Ok(l),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    pub(super) fn now_listening(self: &Arc<Self>, port: Option<u16>) {
        *lock(&self.port) = port;
        if let Some(p) = port {
            let changed = {
                let mut s = lock(&self.settings);
                std::mem::replace(&mut s.port, p) != p
            };
            if changed {
                self.saver.save_soon();
            }
        }
        self.find_addrs();
        self.dirty.notify_one();
    }

    fn accept(self: &Arc<Self>, io: BoxIo, from: SocketAddr) {
        if self.is_asleep() {
            return;
        }
        let Some(permit) = self.callers.admit(from.ip()) else {
            return;
        };
        let me = self.clone();
        self.spawn(async move {
            let call = async {
                let limit = me.timings.handshake;
                let silent = |_| Err(Unwelcome::Refused);
                match timeout(limit, me.welcome(io, from.ip(), &permit))
                    .await
                    .unwrap_or_else(silent)?
                {
                    // Pairing has a limit of its own for each step.
                    Some(joiner) => me.host_pairing(joiner).await,
                    None => Ok(()),
                }
            };
            let done = tokio::select! {
                r = call => r,
                () = permit.evicted.wait() => return,
            };
            match done {
                Ok(()) => permit.succeeded(),
                Err(Unwelcome::Left) => {}
                Err(Unwelcome::Refused) => permit.misbehaved(),
            }
        });
    }

    /// Lets a device in, or gives back somebody who wants to pair.
    async fn welcome(
        self: &Arc<Self>,
        io: BoxIo,
        from: IpAddr,
        permit: &Permit,
    ) -> Result<Option<Joiner>, Unwelcome> {
        let suspensions = self.suspensions();
        let start = LazyConfigAcceptor::new(rustls::server::Acceptor::default(), io).await?;
        // rustls would let in a caller that names no protocol at all.
        let pairs = start
            .client_hello()
            .alpn()
            .map(|mut a| a.any(|p| p == tls::ALPN_PAIR));
        if pairs.ok_or(Unwelcome::Refused)? {
            permit.wants_to_pair();
            let open = {
                let ui = lock(&self.ui);
                ui.pairing
                    .as_ref()
                    .map(|p| (p.offer.clone(), p.closed.clone()))
            };
            let (offer, closed) = open.ok_or(Unwelcome::Refused)?;
            let stream = start.into_stream(self.tls.server_pair.clone()).await?;
            return Ok(Some(Joiner {
                stream,
                offer,
                closed,
            }));
        }
        let stream = match start
            .into_stream(self.tls.server_sync.clone())
            .into_fallible()
            .await
        {
            Ok(s) => s,
            Err((e, io)) => {
                hang_up(io).await;
                return Err(e.into());
            }
        };
        let certs = stream.get_ref().1.peer_certificates();
        let id = certs
            .and_then(|c| tls::device_of(c.first()?))
            .ok_or(Unwelcome::Refused)?;
        let peer = lock(&self.peers)
            .get(&id)
            .cloned()
            .ok_or(Unwelcome::Refused)?;

        let (mut frames, mut out) = connection::split(stream.into(), peer.heard(self));
        let hello = wire::encode(Msg::Hello(self.hello(false, false)));
        out.write_all(&hello).await?;
        out.flush().await?;
        // A device that dials several addresses drops all but one.
        let theirs = frames.hello().await.map_err(|_| Unwelcome::Left)?;
        let class = if theirs.vpn {
            PathClass::Vpn
        } else {
            PathClass::Lan
        };
        let bulk = theirs.bulk;
        let (we_greeted, dialled, remote_ip) = (true, None, from);
        let greeted = Greeted {
            frames,
            out,
            theirs,
            we_greeted,
            class,
            dialled,
            remote_ip,
            suspensions,
        };
        peer.add_connection(self, greeted, bulk, None);
        Ok(None)
    }
}

/// Why a caller did not get in.
pub(super) enum Unwelcome {
    /// It hung up. A network that comes and goes looks just the same, so that
    /// is no reason to hold it against anybody.
    Left,
    Refused,
}

impl From<io::Error> for Unwelcome {
    fn from(e: io::Error) -> Self {
        use rustls::Error::AlertReceived;
        let alert = |e: &rustls::Error| matches!(e, AlertReceived(_));
        let said_so = e
            .get_ref()
            .and_then(|e| e.downcast_ref())
            .is_some_and(alert);
        // Only what the other side did wrong comes as invalid data.
        if said_so || e.kind() != io::ErrorKind::InvalidData {
            Self::Left
        } else {
            Self::Refused
        }
    }
}

/// Closing with bytes unread can destroy the alert that says why, so give the
/// other side a moment to read it.
async fn hang_up(mut io: BoxIo) {
    let _ = timeout(Duration::from_millis(500), async {
        io.shutdown().await?;
        let mut rest = [0; 1024];
        while io.read(&mut rest).await? > 0 {}
        io::Result::Ok(())
    })
    .await;
}

pub(super) async fn accept_loop(core: Arc<Core>, mut listener: Option<Box<dyn Listener>>) {
    loop {
        let Some(l) = &mut listener else {
            sleep(Duration::from_secs(5)).await;
            listener = core.bind().await.ok();
            if let Some(l) = &listener {
                core.now_listening(Some(l.port()));
            }
            continue;
        };
        let mut errors = 0;
        // Running out of files for a moment is no reason to stop listening.
        while errors < 20 {
            match l.accept().await {
                Ok((io, from)) => {
                    errors = 0;
                    core.accept(io, from);
                }
                Err(_) => {
                    errors += 1;
                    sleep(Duration::from_millis(100)).await;
                }
            }
        }
        listener = None;
        core.now_listening(None);
    }
}
