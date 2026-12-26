//! The messages of a pairing, from both sides.

use super::{
    MAX_ADDRS, PairSide,
    offer::{Offer, link_key},
    pair_link::PairLink,
};
use crate::{
    api::PairingError,
    clock::Clock,
    identity::DeviceId,
    latch::Latch,
    net::BoxIo,
    tls,
    wire::{self, PairEnvelope, PairInfo, PairMsg, PairRefusal},
};
use bytes::BytesMut;
use prost::Message;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::{pin::pin, sync::Mutex, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt},
    time::timeout,
};
use tokio_rustls::{client, server};

/// How long the joiner waits in all. The code is already typed, so there is no
/// person to wait for.
pub(super) const JOINER_LIMIT: Duration = Duration::from_secs(10);

/// How long the host waits at each step. Strangers can connect to it.
pub(super) const HOST_STEP_LIMIT: Duration = Duration::from_secs(2);

// One label for each role and method, so no proof can stand in for another.
pub(super) const QR_JOINER: &str = "clippond pair 1: joiner has the link";

pub(super) const QR_HOST: &str = "clippond pair 1: host has the link";
pub(super) const CODE_JOINER: &str = "clippond pair 1: joiner has the code";
pub(super) const CODE_HOST: &str = "clippond pair 1: host has the code";

/// The host's key, the joiner's key and a value only this TLS connection has.
pub(super) struct Channel(pub(super) [u8; 96]);

impl Channel {
    /// Also returns the key the other side proved it holds.
    pub(super) fn new<D>(
        tls: &rustls::ConnectionCommon<D>,
        me: DeviceId,
        hosting: bool,
    ) -> Result<(DeviceId, Channel), PairingError> {
        let peer = tls
            .peer_certificates()
            .and_then(|certs| tls::device_of(certs.first()?))
            .ok_or(PairingError::Unreachable)?;
        if peer == me {
            return Err(PairingError::ThisDevice);
        }
        let (host, joiner) = if hosting { (me, peer) } else { (peer, me) };
        // RFC 9266.
        let binding = tls
            .export_keying_material([0; 32], b"EXPORTER-Channel-Binding", Some(b""))
            .map_err(|_| PairingError::Unreachable)?;
        let mut all = [0; 96];
        all[..32].copy_from_slice(&host.0);
        all[32..64].copy_from_slice(&joiner.0);
        all[64..].copy_from_slice(&binding);
        Ok((peer, Channel(all)))
    }

    /// Compare the result with `==` against a slice. That takes constant time.
    pub(super) fn proof(&self, label: &str, key: &[u8; 32]) -> blake3::Hash {
        blake3::Hasher::new_keyed(key)
            .update(label.as_bytes())
            .update(&self.0)
            .finalize()
    }

    pub(super) fn spake(&self, code: &str, hosting: bool) -> (Spake2<Ed25519Group>, Vec<u8>) {
        let password = Password::new([code.as_bytes(), &self.0].concat());
        let (joiner, host) = (Identity::new(b"joiner"), Identity::new(b"host"));
        if hosting {
            Spake2::start_b(&password, &joiner, &host)
        } else {
            Spake2::start_a(&password, &joiner, &host)
        }
    }
}

/// None for anything that is not a point from the other role. A point with a
/// known structure, such as the identity, gives a key that proves nothing.
pub(super) fn spake_key(state: Spake2<Ed25519Group>, theirs: &[u8]) -> Option<[u8; 32]> {
    state.finish(theirs).ok()?.try_into().ok()
}

/// Answers one joiner. Returns the new device once it has been committed.
pub(super) async fn host(
    mut stream: server::TlsStream<BoxIo>,
    me: &dyn PairSide,
    offer: &Mutex<Offer>,
    clock: &dyn Clock,
) -> Result<DeviceId, PairingError> {
    let (reply, result) = match admit(&mut stream, me, offer, clock).await {
        Ok((peer, mine)) => (PairMsg::Info(mine), Ok(peer)),
        Err(why) => (PairMsg::Fail(refusal(why) as i32), Err(why)),
    };
    // The outcome stands even if the joiner never hears it.
    let _ = in_time(async {
        send(&mut stream, reply).await?;
        stream
            .shutdown()
            .await
            .map_err(|_| PairingError::Unreachable)
    })
    .await;
    result
}

/// Answers one joiner for as long as the pairing window is open. None if it closed
/// before anybody was added.
///
/// A window may close because the new device has turned up in the list, and that
/// happens while the device still waits for our info. So once the offer is used up
/// the exchange runs to its end. Another one that shares the offer can't add
/// anybody any more, and ends by its own limits.
pub(crate) async fn host_while_open(
    stream: server::TlsStream<BoxIo>,
    me: &dyn PairSide,
    offer: &Mutex<Offer>,
    clock: &dyn Clock,
    closed: &Latch,
) -> Option<Result<DeviceId, PairingError>> {
    let mut exchange = pin!(host(stream, me, offer, clock));
    tokio::select! {
        // First, so that nobody is added once the user has closed it.
        biased;
        () = closed.wait() => {}
        result = &mut exchange => return Some(result),
    }
    let used = offer.lock().unwrap().is_used();
    if used { Some(exchange.await) } else { None }
}

/// Commits the joiner. Returns its key, and our info to send in return.
async fn admit(
    stream: &mut server::TlsStream<BoxIo>,
    me: &dyn PairSide,
    offer: &Mutex<Offer>,
    clock: &dyn Clock,
) -> Result<(DeviceId, PairInfo), PairingError> {
    let (peer, channel) = Channel::new(stream.get_ref().1, me.id(), true)?;
    let (secret, proof) = match in_time(receive(stream)).await? {
        PairMsg::Proof(theirs) => {
            let proves = |key: &_| channel.proof(QR_JOINER, key) == *theirs;
            let secret = offer.lock().unwrap().check_link(clock.boot_ms(), proves)?;
            (secret, channel.proof(QR_HOST, &link_key(&secret)))
        }
        PairMsg::Spake(theirs) => {
            let (secret, code) = offer.lock().unwrap().start_code(clock.boot_ms())?;
            let (state, ours) = channel.spake(&code, true);
            let key = spake_key(state, &theirs).ok_or(PairingError::Unreachable)?;
            // Our half looks the same for every code. The joiner can test a
            // guess only by sending a proof, so leaving before that is no try.
            in_time(send(stream, PairMsg::Spake(ours))).await?;
            let PairMsg::Proof(theirs) = in_time(receive(stream)).await? else {
                return Err(PairingError::Unreachable);
            };
            let right = channel.proof(CODE_JOINER, &key) == *theirs;
            offer
                .lock()
                .unwrap()
                .judge_code(&secret, clock.boot_ms(), right)?;
            (secret, channel.proof(CODE_HOST, &key))
        }
        _ => return Err(PairingError::Unreachable),
    };
    let mine = info_for(me, &peer)?;
    in_time(send(stream, PairMsg::Proof(proof.as_bytes().to_vec()))).await?;
    let PairMsg::Info(theirs) = in_time(receive(stream)).await? else {
        return Err(PairingError::Unreachable);
    };
    offer.lock().unwrap().use_up(&secret, clock.boot_ms())?;
    commit(me, peer, &theirs).await?;
    Ok((peer, mine))
}

/// Has no limit, or it could report a failure for a device that was saved.
async fn commit(me: &dyn PairSide, peer: DeviceId, theirs: &PairInfo) -> Result<(), PairingError> {
    if me.commit(peer, theirs).await {
        Ok(())
    } else {
        Err(PairingError::TooManyDevices)
    }
}

async fn in_time<T>(
    step: impl Future<Output = Result<T, PairingError>>,
) -> Result<T, PairingError> {
    timeout(HOST_STEP_LIMIT, step)
        .await
        .unwrap_or(Err(PairingError::Unreachable))
}

fn info_for(me: &dyn PairSide, peer: &DeviceId) -> Result<PairInfo, PairingError> {
    let mut info = me.info_for(peer).ok_or(PairingError::TooManyDevices)?;
    // A computer can have a great many, and the message has to fit.
    info.addrs.truncate(MAX_ADDRS);
    Ok(info)
}

/// Joins the device whose QR code gave `link`.
pub async fn join_with_link(
    mut stream: client::TlsStream<BoxIo>,
    me: &dyn PairSide,
    link: &PairLink,
) -> Result<DeviceId, PairingError> {
    let (peer, channel) = Channel::new(stream.get_ref().1, me.id(), false)?;
    // The TLS config should have pinned this key. Don't rely on the caller.
    if peer != link.key {
        return Err(PairingError::WrongDevice);
    }
    let mine = info_for(me, &peer)?;
    let key = link_key(&link.secret);
    let exchange = async {
        let proof = channel.proof(QR_JOINER, &key).as_bytes().to_vec();
        send(&mut stream, PairMsg::Proof(proof)).await?;
        finish(&mut stream, mine, channel.proof(QR_HOST, &key)).await
    };
    let theirs = timeout(JOINER_LIMIT, exchange)
        .await
        .unwrap_or(Err(PairingError::Unreachable))?;
    commit(me, peer, &theirs).await?;
    Ok(peer)
}

/// Joins the device showing `code`. Each call gives whoever answers one guess
/// at the code, so call it once each time the user types one.
pub async fn join_with_code(
    mut stream: client::TlsStream<BoxIo>,
    me: &dyn PairSide,
    code: &str,
) -> Result<DeviceId, PairingError> {
    // People type the gap they see in "123 456".
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(PairingError::WrongCode);
    }
    let (peer, channel) = Channel::new(stream.get_ref().1, me.id(), false)?;
    let mine = info_for(me, &peer)?;
    let exchange = async {
        let (state, ours) = channel.spake(&code, false);
        send(&mut stream, PairMsg::Spake(ours)).await?;
        let PairMsg::Spake(theirs) = receive_from_host(&mut stream).await? else {
            return Err(PairingError::Unreachable);
        };
        let key = spake_key(state, &theirs).ok_or(PairingError::Unreachable)?;
        let proof = channel.proof(CODE_JOINER, &key).as_bytes().to_vec();
        send(&mut stream, PairMsg::Proof(proof)).await?;
        finish(&mut stream, mine, channel.proof(CODE_HOST, &key)).await
    };
    let theirs = timeout(JOINER_LIMIT, exchange)
        .await
        .unwrap_or(Err(PairingError::Unreachable))?;
    commit(me, peer, &theirs).await?;
    Ok(peer)
}

/// The joiner's last steps. Returns what the host says about itself.
async fn finish(
    stream: &mut client::TlsStream<BoxIo>,
    mine: PairInfo,
    expected: blake3::Hash,
) -> Result<PairInfo, PairingError> {
    let PairMsg::Proof(proof) = receive_from_host(stream).await? else {
        return Err(PairingError::Unreachable);
    };
    if expected != *proof {
        return Err(PairingError::WrongDevice);
    }
    send(stream, PairMsg::Info(mine)).await?;
    let PairMsg::Info(theirs) = receive_from_host(stream).await? else {
        return Err(PairingError::Unreachable);
    };
    Ok(theirs)
}

fn refusal(why: PairingError) -> PairRefusal {
    match why {
        PairingError::WrongCode => PairRefusal::WrongCode,
        PairingError::Expired => PairRefusal::Expired,
        PairingError::TooManyTries => PairRefusal::TooManyTries,
        PairingError::TooManyDevices => PairRefusal::Full,
        _ => PairRefusal::Other,
    }
}

/// The host's next message. Only the joiner heeds a `Fail`.
async fn receive_from_host(stream: &mut client::TlsStream<BoxIo>) -> Result<PairMsg, PairingError> {
    match receive(stream).await? {
        PairMsg::Fail(why) => Err(match PairRefusal::try_from(why) {
            Ok(PairRefusal::WrongCode) => PairingError::WrongCode,
            Ok(PairRefusal::Expired) => PairingError::Expired,
            Ok(PairRefusal::TooManyTries) => PairingError::TooManyTries,
            Ok(PairRefusal::Full) => PairingError::TooManyDevices,
            Ok(PairRefusal::Other) | Err(_) => PairingError::NotReady,
        }),
        msg => Ok(msg),
    }
}

/// A lost connection and a message that makes no sense both end the exchange.
pub(super) async fn receive(
    stream: &mut (impl AsyncRead + Unpin),
) -> Result<PairMsg, PairingError> {
    let frame = wire::read_frame(stream, wire::MAX_PAIR_FRAME)
        .await
        .map_err(|_| PairingError::Unreachable)?;
    PairEnvelope::decode(frame)
        .ok()
        .and_then(|e| e.msg)
        .ok_or(PairingError::Unreachable)
}

pub(super) async fn send(
    stream: &mut (impl AsyncWrite + Unpin),
    msg: PairMsg,
) -> Result<(), PairingError> {
    let mut frame = BytesMut::new();
    wire::encode_into(&PairEnvelope { msg: Some(msg) }, &mut frame);
    stream
        .write_all(&frame)
        .await
        .map_err(|_| PairingError::Unreachable)?;
    stream.flush().await.map_err(|_| PairingError::Unreachable)
}
