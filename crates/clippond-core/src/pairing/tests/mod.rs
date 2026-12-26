mod attacks;
mod exchange;
mod screen;

use super::*;
use super::{
    exchange::{
        CODE_HOST, CODE_JOINER, Channel, HOST_STEP_LIMIT, JOINER_LIMIT, QR_HOST, QR_JOINER, host,
        host_while_open, join_with_code, join_with_link, receive, send, spake_key,
    },
    offer::{OFFER_MS, Offer, link_key, random_code},
    pair_link::{LINK_START, MAX_LINK, PairLink},
};
use crate::{
    api::PairingError,
    clock::Clock,
    identity::DeviceId,
    latch::Latch,
    net::{BoxFuture, BoxIo, PathAddr},
    wire::{self, PairEnvelope, PairInfo, PairMsg, PairRefusal},
};
use crate::{
    identity::Identity as DeviceKey,
    tls::{Tls, Trust, server_name},
};
use bytes::BytesMut;
use data_encoding::BASE64URL_NOPAD;
use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use std::{sync::Mutex, time::Duration};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::time::Instant;
use tokio_rustls::{TlsAcceptor, TlsConnector};
use tokio_rustls::{client, server};

type Joining = client::TlsStream<BoxIo>;
type Hosting = server::TlsStream<BoxIo>;

struct Device {
    name: &'static str,
    key: DeviceKey,
    tls: Tls,
    saved: Mutex<Vec<(DeviceId, PairInfo)>>,
    /// How many more devices fit.
    room: AtomicU64,
}

impl Device {
    fn new(name: &'static str) -> Self {
        let key = DeviceKey::generate();
        let tls = Tls::new(&key, Arc::new(Trust::default()));
        Self {
            name,
            key,
            tls,
            saved: Mutex::default(),
            room: AtomicU64::new(9),
        }
    }
    /// What it tells `peer`.
    fn info(&self, peer: &Device) -> PairInfo {
        self.info_for(&peer.id()).unwrap()
    }
    fn saved(&self) -> Vec<(DeviceId, PairInfo)> {
        self.saved.lock().unwrap().clone()
    }
}

impl PairSide for Device {
    fn id(&self) -> DeviceId {
        self.key.id
    }
    fn info_for(&self, peer: &DeviceId) -> Option<PairInfo> {
        (self.room.load(Ordering::Relaxed) > 0).then(|| PairInfo {
            name: self.name.into(),
            platform: "test".into(),
            addrs: vec!["127.0.0.1:1".into()],
            discovery_id: format!("{}-id", self.name),
            your_epoch: peer.0[0].into(),
        })
    }
    fn commit<'a>(&'a self, peer: DeviceId, info: &'a PairInfo) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            let less = |n: u64| n.checked_sub(1);
            if self
                .room
                .try_update(Ordering::Relaxed, Ordering::Relaxed, less)
                .is_err()
            {
                return false;
            }
            self.saved.lock().unwrap().push((peer, info.clone()));
            true
        })
    }
}

#[derive(Default)]
struct TestClock(AtomicU64);

impl Clock for TestClock {
    fn wall_ms(&self) -> u64 {
        panic!("pairing must not trust the wall clock")
    }
    fn boot_ms(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// A device with its pairing window open, and one that wants to join.
struct Pair {
    h: Device,
    j: Device,
    offer: Mutex<Offer>,
    clock: TestClock,
}

impl Pair {
    fn new() -> Self {
        let clock = TestClock::default();
        clock.0.store(5_000, Ordering::Relaxed);
        let offer = Mutex::new(Offer::new(clock.boot_ms()));
        Self {
            h: Device::new("host"),
            j: Device::new("joiner"),
            offer,
            clock,
        }
    }
    fn advance(&self, ms: u64) {
        self.clock.0.fetch_add(ms, Ordering::Relaxed);
    }
    fn code(&self) -> String {
        self.offer.lock().unwrap().code().unwrap()
    }
    fn wrong_code(&self) -> String {
        let right: u32 = self.offer.lock().unwrap().code.parse().unwrap();
        format!("{:06}", (right + 1) % 1_000_000)
    }
    fn link(&self) -> PairLink {
        self.offer
            .lock()
            .unwrap()
            .link(self.h.id(), &[], 0)
            .parse()
            .unwrap()
    }
    async fn host(&self, s: Hosting) -> Result<DeviceId, PairingError> {
        host(s, &self.h, &self.offer, &self.clock).await
    }
    /// What each side made of it, host first.
    async fn by_link(&self, link: &PairLink) -> [Result<DeviceId, PairingError>; 2] {
        let (c, s) = connect(&self.j, &self.h).await;
        let (h, j) = tokio::join!(self.host(s), join_with_link(c, &self.j, link));
        [h, j]
    }
    async fn by_code(&self, code: &str) -> [Result<DeviceId, PairingError>; 2] {
        let (c, s) = connect(&self.j, &self.h).await;
        let (h, j) = tokio::join!(self.host(s), join_with_code(c, &self.j, code));
        [h, j]
    }
    #[track_caller]
    fn assert_paired(&self, results: [Result<DeviceId, PairingError>; 2]) {
        assert_eq!(results, [Ok(self.j.id()), Ok(self.h.id())]);
        assert_eq!(self.h.saved(), [(self.j.id(), self.j.info(&self.h))]);
        assert_eq!(self.j.saved(), [(self.h.id(), self.h.info(&self.j))]);
    }
    #[track_caller]
    fn assert_nothing_saved(&self) {
        assert_eq!((self.h.saved(), self.j.saved()), (vec![], vec![]));
    }
}

async fn connect_with(
    config: Arc<rustls::ClientConfig>,
    to: &Device,
    buffer: usize,
) -> std::io::Result<(Joining, Hosting)> {
    let (a, b) = tokio::io::duplex(buffer);
    tokio::try_join!(
        TlsConnector::from(config).connect(server_name(), Box::new(a) as BoxIo),
        TlsAcceptor::from(to.tls.server_pair.clone()).accept(Box::new(b) as BoxIo),
    )
}

/// The joiner accepts any key, so the pairing code has to catch a wrong one.
async fn connect(from: &Device, to: &Device) -> (Joining, Hosting) {
    connect_with(from.tls.client_pair(None), to, 16 << 10)
        .await
        .unwrap()
}

fn channel_of(s: &Joining, me: &Device) -> Channel {
    Channel::new(s.get_ref().1, me.id(), false).unwrap().1
}

fn channel_to(s: &Hosting, me: &Device) -> Channel {
    Channel::new(s.get_ref().1, me.id(), true).unwrap().1
}

fn proof(of: blake3::Hash) -> PairMsg {
    PairMsg::Proof(of.as_bytes().to_vec())
}

async fn receive_proof(s: &mut (impl AsyncRead + Unpin)) -> Vec<u8> {
    let PairMsg::Proof(p) = receive(s).await.unwrap() else {
        panic!("expected Proof")
    };
    p
}

fn fail(why: PairRefusal) -> Result<PairMsg, PairingError> {
    Ok(PairMsg::Fail(why as i32))
}

/// A hand-made joiner that has done everything but send its proof.
async fn almost_join(s: &mut Joining, channel: &Channel, code: &str) -> [u8; 32] {
    let (state, ours) = channel.spake(code, false);
    send(s, PairMsg::Spake(ours)).await.unwrap();
    let PairMsg::Spake(theirs) = receive(s).await.unwrap() else {
        panic!("expected Spake")
    };
    spake_key(state, &theirs).unwrap()
}
