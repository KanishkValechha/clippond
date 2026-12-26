//! A device under the test's control that speaks the protocol by hand.

use crate::*;
use clippond_clipboard::ClipId;
use clippond_core::{
    clip::{ClipMeta, Stamp, content_hash, new_id},
    identity::Identity,
    net::BoxIo,
    testing::connect_as,
    wire::{self, Msg},
};
use std::{io, net::SocketAddr};
use tokio::io::{AsyncWriteExt, ReadHalf, WriteHalf};

pub type Tls = tokio_rustls::TlsStream<BoxIo>;

/// A device under the test's control, speaking the protocol by hand.
pub struct Raw {
    r: ReadHalf<Tls>,
    w: WriteHalf<Tls>,
}

pub fn key(lab: &Lab, i: usize) -> Identity {
    Identity::load_or_create(&lab.path(i).join("device.key")).unwrap()
}

impl Raw {
    pub fn new(io: Tls) -> Self {
        let (r, w) = tokio::io::split(io);
        Self { r, w }
    }
    /// Connects as a trusted device and says hello.
    pub async fn connect(host: &MemHost, me: &Identity, to: &Dev, bulk: bool) -> Self {
        let hello = wire::Hello {
            name: "raw".into(),
            session: 7,
            bulk,
            ..Default::default()
        };
        Self::greet(host, me, to, hello).await
    }
    pub async fn greet(host: &MemHost, me: &Identity, to: &Dev, hello: wire::Hello) -> Self {
        let addr: SocketAddr = format!("10.0.0.1:{PORT}").parse().unwrap();
        let io = host.dial(addr).await.unwrap();
        let mut raw = Self::new(connect_as(io, me, me, to.id).await.unwrap());
        assert!(matches!(raw.read().await.unwrap(), Msg::Hello(_)));
        raw.write(Msg::Hello(hello)).await;
        raw
    }
    pub async fn read(&mut self) -> io::Result<Msg> {
        loop {
            let f = wire::read_frame(&mut self.r, wire::MAX_FRAME).await?;
            if let Some(m) = wire::decode(f)? {
                return Ok(m);
            }
        }
    }
    pub async fn write(&mut self, m: Msg) {
        self.bytes(&wire::encode(m)).await;
    }
    pub async fn bytes(&mut self, b: &[u8]) {
        // The engine may have hung up already, which is what is being tested.
        let _ = self.w.write_all(b).await;
        let _ = self.w.flush().await;
    }
    pub async fn answers(&mut self) -> bool {
        self.write(Msg::Ping(wire::Ping {
            nonce: 99,
            clock_ms: 0,
            clip: None,
        }))
        .await;
        timeout(secs(1), async {
            loop {
                match self.read().await {
                    Ok(Msg::Pong(p)) if p.nonce == 99 => return true,
                    Ok(_) => {}
                    Err(_) => return false,
                }
            }
        })
        .await
        .unwrap_or(false)
    }
    pub async fn ack_for(&mut self, id: ClipId) -> wire::Ack {
        loop {
            if let Msg::Ack(a) = self.read().await.unwrap()
                && a.id == id.0
            {
                return a;
            }
        }
    }
}

/// A clip as a device would announce it.
pub fn clip_of(from: DeviceId, data: &ClipData, at: u64) -> (ClipMeta, wire::Clip) {
    let meta = ClipMeta {
        id: new_id(),
        origin: from,
        stamp: Stamp {
            ms: 1_900_000_000_000 + at,
            counter: 0,
        },
        hash: content_hash(data),
        parts: data
            .parts
            .iter()
            .map(|(f, b)| (*f, b.len() as u64))
            .collect(),
    };
    let c = meta.to_wire(0, None);
    (meta, c)
}

/// Two engines, and a third trusted device without one.
pub async fn with_raw() -> (Lab, Dev, Dev, Arc<MemHost>, Identity) {
    let lab = Lab::new(&["alpha", "beta", "raw"], false);
    let (a, b) = (lab.start(0).await, lab.start(1).await);
    meet(&[&a, &b]).await;
    let (host, me) = (lab.host(2), key(&lab, 2));
    (lab, a, b, host, me)
}
