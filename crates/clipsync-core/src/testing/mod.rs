//! For tests only: a network in memory, traffic that goes wrong on request, a
//! clock that follows tokio's, and connections made with borrowed keys.

mod clock;
mod network;
mod shaper;

pub use clock::TestClock;
pub use network::{MemHost, MemNet};
pub use shaper::{Mode, Shaper};

use crate::{
    identity::{DeviceId, Identity},
    members::Members,
    net::{BoxIo, PathAddr},
    store::Store,
    tls::{Tls, Trust, server_name},
    wire,
};
use std::{io, path::Path, sync::Arc};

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
