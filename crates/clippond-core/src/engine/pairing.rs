//! Adding a device, from the window that is open here or towards one elsewhere.

use super::{Core, listen::Unwelcome};
use crate::{
    api::{NoticeKind, PairingAttempt, PairingError},
    discovery,
    identity::DeviceId,
    latch::Latch,
    lock,
    net::{BoxFuture, BoxIo, PathAddr},
    pairing::{self, Offer, PairLink, PairSide},
    tls, wire,
};
use std::{
    future::Future,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    task::{AbortHandle, JoinSet},
    time::{sleep, timeout},
};
use tokio_rustls::TlsConnector;

/// The open pairing window.
pub(super) struct Pairing {
    pub(super) offer: Arc<Mutex<Offer>>,
    pub(super) expires_at_ms: u64,
    pub(super) closed: Arc<Latch>,
    renewal: AbortHandle,
}

impl Drop for Pairing {
    fn drop(&mut self) {
        self.renewal.abort();
        // Ends an exchange that is under way, unless it has added its device.
        self.closed.set();
    }
}

/// The engine's side of a pairing.
pub(super) struct EngineSide(pub(super) Arc<Core>);

impl PairSide for EngineSide {
    fn id(&self) -> DeviceId {
        self.0.me
    }

    fn info_for(&self, peer: &DeviceId) -> Option<wire::PairInfo> {
        let core = &self.0;
        let s = core.status();
        let discovery_id = core.discovery_id();
        let m = core.members.read();
        m.has_room(peer).then(|| wire::PairInfo {
            name: s.name,
            platform: core.platform.clone(),
            addrs: s.addrs,
            discovery_id,
            your_epoch: m.next_epoch(peer),
        })
    }

    fn commit<'a>(&'a self, peer: DeviceId, info: &'a wire::PairInfo) -> BoxFuture<'a, bool> {
        let (core, info) = (self.0.clone(), info.clone());
        // On a thread that may wait for the disk.
        let done = self
            .0
            .runtime
            .spawn_blocking(move || core.add_paired(peer, &info));
        Box::pin(async { done.await.unwrap_or(false) })
    }
}

impl Core {
    /// Adds a device the user has just paired. False if there is no room.
    fn add_paired(self: &Arc<Self>, id: DeviceId, info: &wire::PairInfo) -> bool {
        let name = self.members.change(|m| {
            m.pair(id, info)
                .then(|| m.get(&id).map(|m| m.shown()).unwrap_or_default())
        });
        let Some(name) = name else { return false };
        if !self.save_now() {
            self.saver.save_soon();
        }
        self.start_peer(id);
        self.notice(
            NoticeKind::DeviceAdded {
                device: id,
                name,
                by: None,
                by_id: None,
            },
            None,
        );
        self.tell_members(Some(id));
        true
    }

    /// Opens the pairing window, or renews what it shows. A window that has
    /// been closed stays closed.
    pub(super) fn open_pairing(self: &Arc<Self>, renew: Option<&Arc<Mutex<Offer>>>) {
        let now = self.clock.boot_ms();
        let mut ui = lock(&self.ui);
        let offer = match (renew, &ui.pairing) {
            (None, _) => Offer::new(now),
            (Some(old), Some(p)) if Arc::ptr_eq(old, &p.offer) => lock(old).renew(now),
            _ => return,
        };
        let offer = Arc::new(Mutex::new(offer));
        let (me, mine) = (self.clone(), offer.clone());
        let renewal = self.spawn(async move {
            let expires = now + pairing::OFFER_MS;
            // The offer goes by the boot clock, and this timer stops in sleep.
            while let left @ 1.. = expires.saturating_sub(me.clock.boot_ms()) {
                sleep(Duration::from_millis(left.min(5000))).await;
            }
            me.open_pairing(Some(&mine));
        });
        let expires_at_ms = self.clock.wall_ms() + pairing::OFFER_MS;
        match &mut ui.pairing {
            // The window is still the same one, so nothing under way ends.
            Some(p) if renew.is_some() => {
                p.offer = offer;
                p.expires_at_ms = expires_at_ms;
                std::mem::replace(&mut p.renewal, renewal).abort();
            }
            window => {
                let closed = Arc::new(Latch::new());
                *window = Some(Pairing {
                    offer,
                    expires_at_ms,
                    closed,
                    renewal,
                });
            }
        }
        drop(ui);
        self.dirty.notify_one();
    }

    /// Replaces the attempt this device had under way, if any.
    pub(super) fn join(
        self: &Arc<Self>,
        attempt: impl Future<Output = Result<DeviceId, PairingError>> + Send + 'static,
    ) {
        let mut ui = lock(&self.ui);
        if let Some(old) = ui.joining.take() {
            old.abort();
        }
        ui.attempt = Some(PairingAttempt::Connecting);
        let me = self.clone();
        ui.joining = Some(self.spawn(async move {
            let done = match attempt.await {
                Ok(device) => {
                    let name = me.members.read().get(&device).map(|m| m.shown());
                    PairingAttempt::Paired {
                        device,
                        name: name.unwrap_or_default(),
                    }
                }
                Err(why) => PairingAttempt::Failed { why },
            };
            lock(&me.ui).attempt = Some(done);
            me.dirty.notify_one();
        }));
    }

    pub(super) async fn join_by_link(
        self: &Arc<Self>,
        link: &str,
    ) -> Result<DeviceId, PairingError> {
        let link: PairLink = link.parse()?;
        if link.key == self.me {
            return Err(PairingError::ThisDevice);
        }
        let to = link
            .addrs
            .iter()
            .filter(|a| self.may_dial(a))
            .map(|a| a.addr)
            .collect();
        let stream = self.reach_host(to, Some(link.key)).await?;
        pairing::join_with_link(stream, &EngineSide(self.clone()), &link).await
    }

    pub(super) async fn join_by_code(
        self: &Arc<Self>,
        target: &str,
        code: &str,
    ) -> Result<DeviceId, PairingError> {
        let to: Vec<Vec<SocketAddr>> = if let Some(id) = target.strip_prefix(discovery::KEY_PREFIX)
        {
            let dialled = |from: &Vec<PathAddr>| {
                from.iter()
                    .filter(|a| self.may_dial(a))
                    .map(|a| a.addr)
                    .collect()
            };
            let nearby = lock(&self.nearby);
            let near = nearby.iter().find(|n| n.id == id);
            near.into_iter()
                .flat_map(|n| &n.addrs)
                .map(dialled)
                .collect()
        } else if let Ok(a) = target.parse::<PathAddr>() {
            vec![vec![a.addr]]
        } else {
            match tokio::net::lookup_host(target).await {
                Ok(found) => vec![found.collect()],
                Err(_) => return Err(PairingError::Unreachable),
            }
        };
        // Not all at once, or a liar who copied the ID and answers faster would
        // have the right code fail each time.
        let mut reached = Err(PairingError::Unreachable);
        for from_one in to {
            reached = self.reach_host(from_one, None).await;
            if !matches!(reached, Err(PairingError::Unreachable)) {
                break;
            }
        }
        let stream = reached?;
        // Once only. Every call gives whoever answers a guess at the code.
        pairing::join_with_code(stream, &EngineSide(self.clone()), code).await
    }

    /// Dials every address at once and keeps the first that answers.
    async fn reach_host(
        &self,
        to: Vec<SocketAddr>,
        key: Option<DeviceId>,
    ) -> Result<tokio_rustls::client::TlsStream<BoxIo>, PairingError> {
        let config = self.tls.client_pair(key);
        let mut all = JoinSet::new();
        for addr in to {
            let (net, tls) = (self.net.clone(), TlsConnector::from(config.clone()));
            all.spawn(async move {
                let io = net
                    .dial(addr)
                    .await
                    .map_err(|_| PairingError::Unreachable)?;
                tls.connect(tls::server_name(), io).await.map_err(|e| {
                    use rustls::{AlertDescription::NoApplicationProtocol, Error};
                    match e.get_ref().and_then(|e| e.downcast_ref()) {
                        Some(Error::InvalidCertificate(_)) => PairingError::WrongDevice,
                        Some(Error::AlertReceived(NoApplicationProtocol)) => {
                            PairingError::NeedsUpdate
                        }
                        // It hangs up when its pairing screen is closed.
                        _ => PairingError::NotReady,
                    }
                })
            });
        }
        let mut why = PairingError::Unreachable;
        let race = async {
            while let Some(r) = all.join_next().await {
                match r {
                    Ok(Ok(s)) => return Some(s),
                    Ok(Err(e)) if why == PairingError::Unreachable => why = e,
                    _ => {}
                }
            }
            None
        };
        timeout(self.timings.handshake, race)
            .await
            .ok()
            .flatten()
            .ok_or(why)
    }

    pub(super) async fn host_pairing(self: &Arc<Self>, joiner: Joiner) -> Result<(), Unwelcome> {
        /// However the exchange ends, an offer that was used up has to be
        /// replaced, as there may be another device to add.
        struct Renew(Arc<Core>, Arc<Mutex<Offer>>);
        impl Drop for Renew {
            fn drop(&mut self) {
                if lock(&self.1).is_used() {
                    self.0.open_pairing(Some(&self.1));
                }
                self.0.dirty.notify_one();
            }
        }
        let Joiner {
            stream,
            offer,
            closed,
        } = joiner;
        let _renew = Renew(self.clone(), offer.clone());
        let side = EngineSide(self.clone());
        match pairing::host_while_open(stream, &side, &offer, &*self.clock, &closed).await {
            Some(Err(_)) => Err(Unwelcome::Refused),
            Some(Ok(_)) | None => Ok(()),
        }
    }
}

/// Somebody at the pairing window who has yet to prove anything.
pub(super) struct Joiner {
    pub(super) stream: tokio_rustls::server::TlsStream<BoxIo>,
    pub(super) offer: Arc<Mutex<Offer>>,
    pub(super) closed: Arc<Latch>,
}
