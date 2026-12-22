//! Pairs two devices over one finished `clipsync-pair/1` TLS stream, by QR
//! link or by six-digit code.
//!
//! TLS tells each side which key the other holds, but not whose key it is. The
//! link or the code settles that. Every proof covers both keys and a value
//! unique to this TLS connection, so nobody can pass it on over another one.
//!
//! ```text
//!           joiner                    host
//! code      Spake
//!                                     Spake
//! both      Proof (the QR code
//!           starts here)
//!                                     Proof
//!           Info
//!                                     Info, once the joiner is saved
//! ```
//!
//! The host answers `Fail` instead when it refuses. Neither side says its name
//! or addresses before the other has proved that it saw the same screen.

use crate::{
    api::PairingError,
    clock::Clock,
    identity::DeviceId,
    net::{BoxFuture, BoxIo, PathAddr},
    tls,
    wire::{self, PairEnvelope, PairInfo, PairMsg, PairRefusal},
};
use bytes::BytesMut;
use data_encoding::BASE64URL_NOPAD;
use prost::Message;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::{fmt, str::FromStr, sync::Mutex, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt},
    time::timeout,
};
use tokio_rustls::{client, server};

/// How long an [`Offer`] lasts.
pub const OFFER_MS: u64 = 120_000;
/// How long the joiner waits in all. The code is already typed, so there is no
/// person to wait for.
const LIMIT: Duration = Duration::from_secs(10);
/// How long the host waits at each step. Strangers can connect to it.
const STEP: Duration = Duration::from_secs(2);
const MAX_TRIES: u8 = 3;
/// And for one pairing screen, however many codes it shows.
const MAX_TRIES_IN_ALL: u8 = 10;
const MAX_LINK: usize = 2048;
const MAX_ADDRS: usize = 16;
const LINK_VERSION: u64 = 1;
const LINK_START: &str = "clipsync://pair?";

// One label for each role and method, so no proof can stand in for another.
const QR_JOINER: &str = "clipsync pair 1: joiner has the link";
const QR_HOST: &str = "clipsync pair 1: host has the link";
const CODE_JOINER: &str = "clipsync pair 1: joiner has the code";
const CODE_HOST: &str = "clipsync pair 1: host has the code";

/// The engine's side of a pairing: who we are, and where the result goes.
pub trait PairSide: Send + Sync {
    fn id(&self) -> DeviceId;
    /// None if there is no room for another device. `your_epoch` depends on who
    /// is asking. See `Members::next_epoch`.
    fn info_for(&self, peer: &DeviceId) -> Option<PairInfo>;
    /// Every proof checked out. Save the device now. False, with nothing
    /// saved, if the last place went to another device meanwhile. This waits for
    /// the disk. Once it has begun, it goes on even if nobody waits for it.
    fn commit<'a>(&'a self, peer: DeviceId, info: &'a PairInfo) -> BoxFuture<'a, bool>;
}

/// What the pairing screen shows. It adds one device at most, by either method,
/// so put a new one in its place after each success.
pub struct Offer {
    secret: [u8; 16],
    code: String,
    expires_ms: u64,
    wrong_codes: u8,
    /// Wrong codes for the offers before this one.
    wrong_before: u8,
    used: bool,
}

impl Offer {
    /// `now_ms` is from the boot clock.
    pub fn new(now_ms: u64) -> Offer {
        let mut secret = [0; 16];
        getrandom::fill(&mut secret).expect("the system has random numbers");
        Offer {
            secret,
            code: random_code(),
            expires_ms: now_ms.saturating_add(OFFER_MS),
            wrong_codes: 0,
            wrong_before: 0,
            used: false,
        }
    }

    /// The next offer for the same pairing screen. A code that was cancelled
    /// stays cancelled, and a screen left open gives nobody guesses for ever.
    pub fn renew(&self, now_ms: u64) -> Offer {
        let wrong_before = self.wrong_before.saturating_add(self.wrong_codes);
        let cancelled = self.wrong_codes >= MAX_TRIES || wrong_before >= MAX_TRIES_IN_ALL;
        let wrong_codes = if cancelled { MAX_TRIES } else { 0 };
        Offer {
            wrong_codes,
            wrong_before,
            ..Offer::new(now_ms)
        }
    }

    /// It has added a device, so there has to be a new one.
    pub(crate) fn is_used(&self) -> bool {
        self.used
    }

    /// None after three wrong codes, and once the offer has been used.
    pub fn code(&self) -> Option<String> {
        (self.wrong_codes < MAX_TRIES && !self.used).then(|| self.code.clone())
    }

    /// What the QR code holds. Keeps the first 16 addresses.
    pub fn link(&self, me: DeviceId, addrs: &[PathAddr], expires_unix_s: u64) -> String {
        let addrs = addrs.iter().take(MAX_ADDRS).copied().collect();
        PairLink {
            key: me,
            addrs,
            expires_unix_s,
            secret: self.secret,
        }
        .to_string()
    }

    fn check_open(&self, now_ms: u64) -> Result<(), PairingError> {
        if self.used || now_ms >= self.expires_ms {
            Err(PairingError::Expired)
        } else {
            Ok(())
        }
    }

    // Any number of exchanges may be under way, so a stranger who stalls is in
    // nobody's way. What counts is decided here, under the lock: three wrong
    // codes between all of them, and one device. Each exchange remembers the
    // secret, because the engine may put a new offer in this one's place.

    /// Gives the secret if the joiner has it too.
    fn check_link(
        &self,
        now_ms: u64,
        proves: impl Fn(&[u8; 32]) -> bool,
    ) -> Result<[u8; 16], PairingError> {
        self.check_open(now_ms)?;
        // A wrong secret is almost always from a QR code that has been renewed.
        if proves(&link_key(&self.secret)) {
            Ok(self.secret)
        } else {
            Err(PairingError::Expired)
        }
    }

    fn start_code(&self, now_ms: u64) -> Result<([u8; 16], String), PairingError> {
        self.check_open(now_ms)?;
        Ok((self.secret, self.code().ok_or(PairingError::TooManyTries)?))
    }

    /// Counts the try before the joiner can learn how it went.
    fn judge_code(
        &mut self,
        secret: &[u8; 16],
        now_ms: u64,
        right: bool,
    ) -> Result<(), PairingError> {
        self.check_same(secret, now_ms)?;
        // Another exchange may have used the last try while this one ran.
        if self.wrong_codes >= MAX_TRIES {
            return Err(PairingError::TooManyTries);
        }
        if right {
            return Ok(());
        }
        self.wrong_codes += 1;
        Err(if self.wrong_codes < MAX_TRIES {
            PairingError::WrongCode
        } else {
            PairingError::TooManyTries
        })
    }

    /// Only the first exchange to get this far adds its device.
    fn use_up(&mut self, secret: &[u8; 16], now_ms: u64) -> Result<(), PairingError> {
        self.check_same(secret, now_ms)?;
        self.used = true;
        Ok(())
    }

    fn check_same(&self, secret: &[u8; 16], now_ms: u64) -> Result<(), PairingError> {
        if self.secret != *secret {
            Err(PairingError::Expired)
        } else {
            self.check_open(now_ms)
        }
    }
}

impl fmt::Debug for Offer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Offer").finish_non_exhaustive()
    }
}

/// Every code from 000000 to 999999 is equally likely.
fn random_code() -> String {
    const CODES: u32 = 1_000_000;
    loop {
        let n = getrandom::u32().expect("the system has random numbers");
        // The top of the range is not a whole million and would favour low codes.
        if n < u32::MAX / CODES * CODES {
            return format!("{:06}", n % CODES);
        }
    }
}

fn link_key(secret: &[u8; 16]) -> [u8; 32] {
    blake3::derive_key("clipsync 2026 pairing link secret", secret)
}

/// What a QR code holds. `Display` writes the whole link, secret included.
/// `Debug` leaves the secret out.
#[derive(Clone, PartialEq)]
pub struct PairLink {
    pub key: DeviceId,
    pub addrs: Vec<PathAddr>,
    /// Only a hint, since clocks disagree. The host decides.
    pub expires_unix_s: u64,
    secret: [u8; 16],
}

impl fmt::Display for PairLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let secret = BASE64URL_NOPAD.encode(&self.secret);
        write!(
            f,
            "{LINK_START}v={LINK_VERSION}&k={}&s={secret}&a=",
            self.key.to_text()
        )?;
        for (i, addr) in self.addrs.iter().enumerate() {
            write!(f, "{}{addr}", if i == 0 { "" } else { "," })?;
        }
        write!(f, "&e={}", self.expires_unix_s)
    }
}

impl fmt::Debug for PairLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairLink")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

impl FromStr for PairLink {
    type Err = PairingError;

    fn from_str(s: &str) -> Result<Self, PairingError> {
        const BAD: PairingError = PairingError::BadLink;
        // Pasted links often bring a line break along.
        let s = s.trim();
        if s.len() > MAX_LINK {
            return Err(BAD);
        }
        let query = s.strip_prefix(LINK_START).ok_or(BAD)?;
        let (mut v, mut k, mut secret, mut a, mut e) = (None, None, None, None, None);
        for field in query.split('&') {
            let (name, value) = field.split_once('=').ok_or(BAD)?;
            let slot = match name {
                "v" => &mut v,
                "k" => &mut k,
                "s" => &mut secret,
                "a" => &mut a,
                "e" => &mut e,
                _ => continue,
            };
            if slot.replace(value).is_some() {
                return Err(BAD);
            }
        }
        // The version comes first, because a later one may change the rest.
        match number(v.ok_or(BAD)?).ok_or(BAD)? {
            LINK_VERSION => {}
            v if v > LINK_VERSION => return Err(PairingError::NeedsUpdate),
            _ => return Err(BAD),
        }
        let secret = BASE64URL_NOPAD
            .decode(secret.ok_or(BAD)?.as_bytes())
            .map_err(|_| BAD)?;
        // `split` gives one empty piece for an empty list.
        let addrs = a.ok_or(BAD)?;
        let addrs = if addrs.is_empty() {
            Vec::new()
        } else {
            addrs
                .split(',')
                .map(|a| a.parse().map_err(|_| BAD))
                .collect::<Result<Vec<_>, _>>()?
        };
        if addrs.len() > MAX_ADDRS {
            return Err(BAD);
        }
        Ok(PairLink {
            key: DeviceId::from_text(k.ok_or(BAD)?).ok_or(BAD)?,
            addrs,
            expires_unix_s: number(e.ok_or(BAD)?).ok_or(BAD)?,
            secret: secret.try_into().map_err(|_| BAD)?,
        })
    }
}

/// Digits only. Rust's own parser would take a plus sign too.
fn number(s: &str) -> Option<u64> {
    if s.bytes().all(|b| b.is_ascii_digit()) {
        s.parse().ok()
    } else {
        None
    }
}

/// The host's key, the joiner's key and a value only this TLS connection has.
struct Channel([u8; 96]);

impl Channel {
    /// Also returns the key the other side proved it holds.
    fn new<D>(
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
    fn proof(&self, label: &str, key: &[u8; 32]) -> blake3::Hash {
        blake3::Hasher::new_keyed(key)
            .update(label.as_bytes())
            .update(&self.0)
            .finalize()
    }

    fn spake(&self, code: &str, hosting: bool) -> (Spake2<Ed25519Group>, Vec<u8>) {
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
fn spake_key(state: Spake2<Ed25519Group>, theirs: &[u8]) -> Option<[u8; 32]> {
    state.finish(theirs).ok()?.try_into().ok()
}

/// Answers one joiner. Returns the new device once it has been committed.
pub async fn host(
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
    let _ = soon(async {
        send(&mut stream, reply).await?;
        stream
            .shutdown()
            .await
            .map_err(|_| PairingError::Unreachable)
    })
    .await;
    result
}

/// Commits the joiner. Returns its key, and our info to send in return.
async fn admit(
    stream: &mut server::TlsStream<BoxIo>,
    me: &dyn PairSide,
    offer: &Mutex<Offer>,
    clock: &dyn Clock,
) -> Result<(DeviceId, PairInfo), PairingError> {
    let (peer, channel) = Channel::new(stream.get_ref().1, me.id(), true)?;
    let (secret, proof) = match soon(receive(stream)).await? {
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
            soon(send(stream, PairMsg::Spake(ours))).await?;
            let PairMsg::Proof(theirs) = soon(receive(stream)).await? else {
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
    soon(send(stream, PairMsg::Proof(proof.as_bytes().to_vec()))).await?;
    let PairMsg::Info(theirs) = soon(receive(stream)).await? else {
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

async fn soon<T>(step: impl Future<Output = Result<T, PairingError>>) -> Result<T, PairingError> {
    timeout(STEP, step)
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
    let theirs = timeout(LIMIT, exchange)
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
        let PairMsg::Spake(theirs) = answer(&mut stream).await? else {
            return Err(PairingError::Unreachable);
        };
        let key = spake_key(state, &theirs).ok_or(PairingError::Unreachable)?;
        let proof = channel.proof(CODE_JOINER, &key).as_bytes().to_vec();
        send(&mut stream, PairMsg::Proof(proof)).await?;
        finish(&mut stream, mine, channel.proof(CODE_HOST, &key)).await
    };
    let theirs = timeout(LIMIT, exchange)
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
    let PairMsg::Proof(proof) = answer(stream).await? else {
        return Err(PairingError::Unreachable);
    };
    if expected != *proof {
        return Err(PairingError::WrongDevice);
    }
    send(stream, PairMsg::Info(mine)).await?;
    let PairMsg::Info(theirs) = answer(stream).await? else {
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
async fn answer(stream: &mut client::TlsStream<BoxIo>) -> Result<PairMsg, PairingError> {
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
async fn receive(stream: &mut (impl AsyncRead + Unpin)) -> Result<PairMsg, PairingError> {
    let frame = wire::read_frame(stream, wire::MAX_PAIR_FRAME)
        .await
        .map_err(|_| PairingError::Unreachable)?;
    PairEnvelope::decode(frame)
        .ok()
        .and_then(|e| e.msg)
        .ok_or(PairingError::Unreachable)
}

async fn send(stream: &mut (impl AsyncWrite + Unpin), msg: PairMsg) -> Result<(), PairingError> {
    let mut frame = BytesMut::new();
    wire::encode_into(&PairEnvelope { msg: Some(msg) }, &mut frame);
    stream
        .write_all(&frame)
        .await
        .map_err(|_| PairingError::Unreachable)?;
    stream.flush().await.map_err(|_| PairingError::Unreachable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        identity::Identity as DeviceKey,
        tls::{Tls, Trust, server_name},
    };
    use std::{
        collections::HashSet,
        sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
        },
    };
    use tokio::time::Instant;
    use tokio_rustls::{TlsAcceptor, TlsConnector};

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

    // The two methods.

    #[tokio::test]
    async fn a_link_pairs_both_sides_once() {
        let p = Pair::new();
        let link = p.link();
        p.assert_paired(p.by_link(&link).await);
        assert_eq!(p.by_link(&link).await, [Err(PairingError::Expired); 2]);
        assert_eq!(p.offer.lock().unwrap().code(), None);
        assert_eq!((p.h.saved().len(), p.j.saved().len()), (1, 1));
    }

    #[tokio::test]
    async fn a_code_pairs_both_sides_once() {
        let p = Pair::new();
        let (code, link) = (p.code(), p.link());
        p.assert_paired(
            p.by_code(&format!(" {} {}\n", &code[..3], &code[3..]))
                .await,
        );
        assert_eq!(p.by_code(&code).await, [Err(PairingError::Expired); 2]);
        assert_eq!(p.by_link(&link).await, [Err(PairingError::Expired); 2]);
        assert_eq!((p.h.saved().len(), p.j.saved().len()), (1, 1));
    }

    #[tokio::test]
    async fn a_wrong_link_secret_is_refused_and_uses_nothing_up() {
        let p = Pair::new();
        let mut wrong = p.link();
        wrong.secret[15] ^= 1;
        for _ in 0..5 {
            assert_eq!(p.by_link(&wrong).await, [Err(PairingError::Expired); 2]);
        }
        p.assert_nothing_saved();
        p.assert_paired(p.by_link(&p.link()).await);
    }

    #[tokio::test]
    async fn both_expire_by_the_boot_clock() {
        let p = Pair::new();
        p.advance(OFFER_MS);
        assert_eq!(p.by_link(&p.link()).await, [Err(PairingError::Expired); 2]);
        assert_eq!(p.by_code(&p.code()).await, [Err(PairingError::Expired); 2]);
        p.assert_nothing_saved();

        let p = Pair::new();
        p.advance(OFFER_MS - 1);
        p.assert_paired(p.by_code(&p.code()).await);
    }

    #[tokio::test]
    async fn a_code_that_expires_halfway_is_refused() {
        let p = Pair::new();
        let (mut c, s) = connect(&p.j, &p.h).await;
        let joiner = async {
            let channel = channel_of(&c, &p.j);
            let key = almost_join(&mut c, &channel, &p.code()).await;
            p.advance(OFFER_MS);
            send(&mut c, proof(channel.proof(CODE_JOINER, &key)))
                .await
                .unwrap();
            receive(&mut c).await
        };
        let (h, j) = tokio::join!(p.host(s), joiner);
        assert_eq!(
            (h, j),
            (Err(PairingError::Expired), fail(PairRefusal::Expired))
        );
        p.assert_nothing_saved();
    }

    #[tokio::test]
    async fn three_wrong_codes_cancel_the_code_but_not_the_link() {
        let p = Pair::new();
        let (code, wrong) = (p.code(), p.wrong_code());
        assert_eq!(p.by_code(&wrong).await, [Err(PairingError::WrongCode); 2]);
        assert_eq!(p.by_code(&wrong).await, [Err(PairingError::WrongCode); 2]);
        assert_eq!(p.code(), code);
        assert_eq!(
            p.by_code(&wrong).await,
            [Err(PairingError::TooManyTries); 2]
        );
        assert_eq!(p.offer.lock().unwrap().code(), None);
        assert_eq!(p.by_code(&code).await, [Err(PairingError::TooManyTries); 2]);
        p.assert_nothing_saved();
        p.assert_paired(p.by_link(&p.link()).await);
    }

    #[tokio::test]
    async fn a_code_that_is_not_six_digits_never_leaves_the_device() {
        let p = Pair::new();
        for code in ["", "12345", "1234567", "12345a", "+12345", "١٢٣"] {
            let (c, mut s) = connect(&p.j, &p.h).await;
            assert_eq!(
                join_with_code(c, &p.j, code).await,
                Err(PairingError::WrongCode)
            );
            assert_eq!(
                receive(&mut s).await,
                Err(PairingError::Unreachable),
                "{code}"
            );
        }
    }

    // Counting tries, and one exchange at a time.

    #[tokio::test]
    async fn leaving_before_the_proof_is_not_a_try_and_leaving_after_it_is() {
        let p = Pair::new();
        let code = p.code();
        for _ in 0..5 {
            let (mut c, s) = connect(&p.j, &p.h).await;
            let leave = async {
                let channel = channel_of(&c, &p.j);
                almost_join(&mut c, &channel, &code).await;
                drop(c);
            };
            assert_eq!(
                tokio::join!(p.host(s), leave).0,
                Err(PairingError::Unreachable)
            );
        }
        assert_eq!(p.code(), code);
        for _ in 0..3 {
            let (mut c, s) = connect(&p.j, &p.h).await;
            let guess = async {
                let channel = channel_of(&c, &p.j);
                almost_join(&mut c, &channel, &code).await;
                send(&mut c, PairMsg::Proof(vec![0; 32])).await.unwrap();
                drop(c);
            };
            tokio::join!(p.host(s), guess).0.unwrap_err();
        }
        assert_eq!(p.offer.lock().unwrap().code(), None);
        p.assert_nothing_saved();
    }

    #[tokio::test]
    async fn exchanges_side_by_side_share_the_three_tries() {
        let p = Pair::new();
        let (code, offer) = (p.code(), &p.offer);
        // Four strangers get ready before any of them guesses.
        let (mut hosts, mut ready) = (Vec::new(), Vec::new());
        for _ in 0..4 {
            let (mut c, s) = connect(&p.j, &p.h).await;
            let mut h = Box::pin(p.host(s));
            let channel = channel_of(&c, &p.j);
            let key = tokio::select! {
                key = almost_join(&mut c, &channel, &code) => key,
                r = &mut h => panic!("{r:?}"),
            };
            hosts.push(h);
            ready.push((c, channel, key));
        }
        let expect = [
            PairingError::WrongCode,
            PairingError::WrongCode,
            PairingError::TooManyTries,
        ];
        for why in expect {
            let (mut c, ..) = ready.remove(0);
            send(&mut c, PairMsg::Proof(vec![0; 32])).await.unwrap();
            assert_eq!(hosts.remove(0).await, Err(why));
        }
        // The last one is right, and too late.
        let (mut c, channel, key) = ready.remove(0);
        send(&mut c, proof(channel.proof(CODE_JOINER, &key)))
            .await
            .unwrap();
        assert_eq!(hosts.remove(0).await, Err(PairingError::TooManyTries));
        assert_eq!(receive(&mut c).await, fail(PairRefusal::TooManyTries));
        assert_eq!(offer.lock().unwrap().code(), None);
        // From now on the host does not even start.
        let (mut c, s) = connect(&p.j, &p.h).await;
        let ours = channel_of(&c, &p.j).spake(&code, false).1;
        send(&mut c, PairMsg::Spake(ours)).await.unwrap();
        assert_eq!(p.host(s).await, Err(PairingError::TooManyTries));
        assert_eq!(receive(&mut c).await, fail(PairRefusal::TooManyTries));
        p.assert_nothing_saved();
    }

    #[tokio::test]
    async fn two_joiners_at_once_add_one_device() {
        for use_link in [false, true] {
            let p = Pair::new();
            let other = Device::new("other");
            let (code, link) = (p.code(), p.link());
            let (c1, s1) = connect(&p.j, &p.h).await;
            let (c2, s2) = connect(&other, &p.h).await;
            let join = async |c, me: &Device| {
                if use_link {
                    join_with_link(c, me, &link).await
                } else {
                    join_with_code(c, me, &code).await
                }
            };
            let r = tokio::join!(p.host(s1), p.host(s2), join(c1, &p.j), join(c2, &other));
            assert_eq!([r.0, r.1].iter().filter(|r| r.is_ok()).count(), 1);
            assert_eq!([r.2, r.3].iter().filter(|r| r.is_ok()).count(), 1);
            assert_eq!(p.h.saved().len(), 1);
            assert_eq!(p.j.saved().len() + other.saved().len(), 1);
        }
    }

    #[tokio::test]
    async fn using_the_link_ends_a_code_exchange_under_way() {
        let p = Pair::new();
        let (mut c, s) = connect(&p.j, &p.h).await;
        let slow = async {
            let channel = channel_of(&c, &p.j);
            let key = almost_join(&mut c, &channel, &p.code()).await;

            let other = Device::new("other");
            let (c2, s2) = connect(&other, &p.h).await;
            let link = p.link();
            let (h, j) = tokio::join!(p.host(s2), join_with_link(c2, &other, &link));
            assert_eq!((h, j), (Ok(other.id()), Ok(p.h.id())));

            send(&mut c, proof(channel.proof(CODE_JOINER, &key)))
                .await
                .unwrap();
            receive(&mut c).await
        };
        let (h, j) = tokio::join!(p.host(s), slow);
        assert_eq!(
            (h, j),
            (Err(PairingError::Expired), fail(PairRefusal::Expired))
        );
        assert_eq!(p.h.saved().len(), 1);
    }

    #[tokio::test]
    async fn an_exchange_does_not_carry_over_to_a_new_offer() {
        for right in [true, false] {
            let p = Pair::new();
            let (mut c, s) = connect(&p.j, &p.h).await;
            let joiner = async {
                let channel = channel_of(&c, &p.j);
                let key = almost_join(&mut c, &channel, &p.code()).await;
                *p.offer.lock().unwrap() = Offer::new(p.clock.boot_ms());
                let label = if right { CODE_JOINER } else { "wrong" };
                send(&mut c, proof(channel.proof(label, &key)))
                    .await
                    .unwrap();
                receive(&mut c).await
            };
            let (h, j) = tokio::join!(p.host(s), joiner);
            assert_eq!(
                (h, j),
                (Err(PairingError::Expired), fail(PairRefusal::Expired))
            );
            assert_eq!(p.offer.lock().unwrap().wrong_codes, 0);
            p.assert_nothing_saved();
        }
    }

    // Peers that stall. Time is paused, so these take no real time.

    #[tokio::test(start_paused = true)]
    async fn strangers_who_stall_block_nobody_and_are_soon_gone() {
        let p = Pair::new();
        let began = Instant::now();
        let (code, wrong) = (p.code(), p.wrong_code());
        // One says nothing at all, one stops before its proof, one after it.
        let (_silent, s1) = connect(&p.j, &p.h).await;
        let (mut c2, s2) = connect(&p.j, &p.h).await;
        let (mut c3, s3) = connect(&p.j, &p.h).await;
        let before = async {
            let channel = channel_of(&c2, &p.j);
            almost_join(&mut c2, &channel, &wrong).await;
        };
        let after = async {
            let channel = channel_of(&c3, &p.j);
            let key = almost_join(&mut c3, &channel, &code).await;
            send(&mut c3, proof(channel.proof(CODE_JOINER, &key)))
                .await
                .unwrap();
            receive_proof(&mut c3).await;
        };
        let real = async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let paired = p.by_code(&code).await;
            assert!(began.elapsed() < STEP);
            paired
        };
        let r = tokio::join!(p.host(s1), p.host(s2), p.host(s3), before, after, real);
        assert_eq!([r.0, r.1, r.2], [Err(PairingError::Unreachable); 3]);
        assert_eq!(began.elapsed().as_secs(), 2);
        p.assert_paired(r.5);
    }

    #[tokio::test]
    async fn an_exchange_that_breaks_off_leaves_the_offer_as_it_was() {
        let p = Pair::new();
        let (code, link) = (p.code(), p.link());
        let (mut c, s) = connect(&p.j, &p.h).await;
        let leave = async {
            let ours = channel_of(&c, &p.j).proof(QR_JOINER, &link_key(&link.secret));
            send(&mut c, proof(ours)).await.unwrap();
            receive_proof(&mut c).await;
            drop(c);
        };
        assert_eq!(
            tokio::join!(p.host(s), leave).0,
            Err(PairingError::Unreachable)
        );
        p.assert_nothing_saved();
        assert_eq!(p.code(), code);
        p.assert_paired(p.by_link(&link).await);
    }

    #[tokio::test(start_paused = true)]
    async fn a_joiner_gives_up_on_a_silent_host() {
        let p = Pair::new();
        for by_link in [true, false] {
            let (c, _s) = connect(&p.j, &p.h).await;
            let began = Instant::now();
            let result = if by_link {
                join_with_link(c, &p.j, &p.link()).await
            } else {
                join_with_code(c, &p.j, "123456").await
            };
            assert_eq!(result, Err(PairingError::Unreachable));
            assert_eq!(began.elapsed().as_secs(), LIMIT.as_secs());
        }
        p.assert_nothing_saved();
    }

    #[tokio::test(start_paused = true)]
    async fn the_host_keeps_a_device_that_never_reads_the_answer() {
        let p = Pair::new();
        let config = p.j.tls.client_pair(None);
        let (mut c, s) = connect_with(config, &p.h, 64).await.unwrap();
        let began = Instant::now();
        let joiner = async {
            let ours = channel_of(&c, &p.j).proof(QR_JOINER, &link_key(&p.link().secret));
            send(&mut c, proof(ours)).await.unwrap();
            receive_proof(&mut c).await;
            send(&mut c, PairMsg::Info(p.j.info(&p.h))).await.unwrap();
        };
        let (h, ()) = tokio::join!(p.host(s), joiner);
        assert_eq!(began.elapsed().as_secs(), STEP.as_secs());
        assert_eq!(h, Ok(p.j.id()));
        assert_eq!(p.h.saved().len(), 1);
    }

    // Attacks.

    /// Ends TLS on both sides with its own key and passes everything along.
    async fn relay(mut from_joiner: Hosting, mut to_host: Joining) {
        let _ = tokio::io::copy_bidirectional(&mut from_joiner, &mut to_host).await;
    }

    #[tokio::test]
    async fn a_man_in_the_middle_of_a_link_is_caught() {
        let p = Pair::new();
        let mitm = Device::new("mitm");
        // TLS refuses it when the key is pinned.
        let pinned = p.j.tls.client_pair(Some(p.h.id()));
        assert!(connect_with(pinned.clone(), &mitm, 16 << 10).await.is_err());
        assert!(connect_with(pinned, &p.h, 16 << 10).await.is_ok());

        // The joiner refuses it when the key is not.
        let (c, from_joiner) = connect(&p.j, &mitm).await;
        let (to_host, s) = connect(&mitm, &p.h).await;
        let link = p.link();
        let r = tokio::join!(
            p.host(s),
            join_with_link(c, &p.j, &link),
            relay(from_joiner, to_host)
        );
        assert_eq!(
            (r.0, r.1),
            (
                Err(PairingError::Unreachable),
                Err(PairingError::WrongDevice)
            )
        );

        // And the host refuses it even if the joiner is careless about both.
        let (c, from_joiner) = connect(&p.j, &mitm).await;
        let (to_host, s) = connect(&mitm, &p.h).await;
        let careless = PairLink {
            key: mitm.id(),
            ..link
        };
        let r = tokio::join!(
            p.host(s),
            join_with_link(c, &p.j, &careless),
            relay(from_joiner, to_host)
        );
        assert_eq!(
            (r.0, r.1),
            (Err(PairingError::Expired), Err(PairingError::Expired))
        );
        p.assert_nothing_saved();
    }

    #[tokio::test]
    async fn a_man_in_the_middle_of_a_code_is_caught() {
        let p = Pair::new();
        let mitm = Device::new("mitm");
        let (c, from_joiner) = connect(&p.j, &mitm).await;
        let (to_host, s) = connect(&mitm, &p.h).await;
        let code = p.code();
        let r = tokio::join!(
            p.host(s),
            join_with_code(c, &p.j, &code),
            relay(from_joiner, to_host)
        );
        assert_eq!(
            (r.0, r.1),
            (Err(PairingError::WrongCode), Err(PairingError::WrongCode))
        );
        assert_eq!(p.offer.lock().unwrap().wrong_codes, 1);
        p.assert_nothing_saved();
    }

    #[tokio::test]
    async fn a_host_that_does_not_know_the_code_is_not_saved() {
        let p = Pair::new();
        let (c, mut s) = connect(&p.j, &p.h).await;
        let fake = async {
            let channel = channel_to(&s, &p.h);
            let PairMsg::Spake(theirs) = receive(&mut s).await.unwrap() else {
                panic!()
            };
            let (state, ours) = channel.spake("111111", true);
            let key = spake_key(state, &theirs).unwrap();
            send(&mut s, PairMsg::Spake(ours)).await.unwrap();
            receive_proof(&mut s).await;
            send(&mut s, proof(channel.proof(CODE_HOST, &key)))
                .await
                .unwrap();
            // It has seen a key and a proof, and never gets a name or address.
            assert_eq!(receive(&mut s).await, Err(PairingError::Unreachable));
        };
        let (j, ()) = tokio::join!(join_with_code(c, &p.j, "222222"), fake);
        assert_eq!(j, Err(PairingError::WrongDevice));

        // Skipping straight to the end does not work either.
        let (c, mut s) = connect(&p.j, &p.h).await;
        send(&mut s, PairMsg::Info(p.h.info(&p.j))).await.unwrap();
        assert_eq!(
            join_with_code(c, &p.j, "222222").await,
            Err(PairingError::Unreachable)
        );
        p.assert_nothing_saved();
    }

    #[tokio::test]
    async fn proofs_fail_on_another_connection() {
        let p = Pair::new();
        let code = p.code();
        // Same two devices, same keys. Only the TLS connection differs.
        let (old, _s) = connect(&p.j, &p.h).await;
        let old = channel_of(&old, &p.j);

        let (mut c, s) = connect(&p.j, &p.h).await;
        send(
            &mut c,
            proof(old.proof(QR_JOINER, &link_key(&p.link().secret))),
        )
        .await
        .unwrap();
        assert_eq!(p.host(s).await, Err(PairingError::Expired));

        // Either half of the code method from the old connection is enough to fail.
        for (spake_old, proof_old) in [(true, true), (true, false), (false, true)] {
            let (mut c, s) = connect(&p.j, &p.h).await;
            let replay = async {
                let new = channel_of(&c, &p.j);
                let spake = if spake_old { &old } else { &new };
                let key = almost_join(&mut c, spake, &code).await;
                let ours = if proof_old { &old } else { &new }.proof(CODE_JOINER, &key);
                send(&mut c, proof(ours)).await.unwrap();
            };
            tokio::join!(p.host(s), replay).0.unwrap_err();
        }
        assert_eq!(p.offer.lock().unwrap().wrong_codes, 3);
        p.assert_nothing_saved();
        p.assert_paired(p.by_link(&p.link()).await);
    }

    /// Changes a few bytes of a message, its length included.
    fn damage(b: &mut Vec<u8>, next: &mut impl FnMut() -> usize) {
        for _ in 0..1 + next() % 3 {
            let at = next() % b.len();
            match next() % 4 {
                0 => b[at] = next() as u8,
                1 => b[at] ^= 1 << (next() % 8),
                2 => b.truncate(at.max(1)),
                _ => b.insert(at, next() as u8),
            }
        }
    }

    fn frame(msg: PairMsg) -> Vec<u8> {
        let mut b = BytesMut::new();
        wire::encode_into(&PairEnvelope { msg: Some(msg) }, &mut b);
        b.to_vec()
    }

    /// One message of an exchange is damaged by whoever sends it. Whatever comes
    /// of that, nobody is saved without a right proof, nobody panics or waits
    /// for ever, and the next one to join still can.
    #[tokio::test(start_paused = true)]
    async fn damaged_messages_never_pair_anybody() {
        let seed = getrandom::u32().unwrap();
        println!("seed {seed}");
        let mut x = u64::from(seed) | 1;
        let mut next = move || {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (x >> 33) as usize
        };
        // 0 to 2 are the joiner's messages, and 3 to 5 the host's.
        for i in 0..600 {
            let which = i % 6;
            let p = Pair::new();
            let code = p.code();
            let (mut c, mut s) = connect(&p.j, &p.h).await;
            let began = Instant::now();
            let mut intact = true;
            let mut says = |n, msg| {
                let mut b = frame(msg);
                if n == which {
                    let before = b.clone();
                    damage(&mut b, &mut next);
                    intact = b == before;
                }
                b
            };
            async fn write(s: &mut (impl AsyncWrite + Unpin), b: Vec<u8>) {
                let _ = s.write_all(&b).await;
                let _ = s.flush().await;
            }
            let (result, saved) = if which < 3 {
                let joiner = async {
                    let channel = channel_of(&c, &p.j);
                    let (state, ours) = channel.spake(&code, false);
                    write(&mut c, says(0, PairMsg::Spake(ours))).await;
                    let Ok(PairMsg::Spake(theirs)) = receive(&mut c).await else {
                        return;
                    };
                    let key = spake_key(state, &theirs).unwrap();
                    write(&mut c, says(1, proof(channel.proof(CODE_JOINER, &key)))).await;
                    let Ok(PairMsg::Proof(_)) = receive(&mut c).await else {
                        return;
                    };
                    write(&mut c, says(2, PairMsg::Info(p.j.info(&p.h)))).await;
                    let _ = receive(&mut c).await;
                };
                (tokio::join!(p.host(s), joiner).0, p.h.saved())
            } else {
                let host = async {
                    let channel = channel_to(&s, &p.h);
                    let Ok(PairMsg::Spake(theirs)) = receive(&mut s).await else {
                        return;
                    };
                    let (state, ours) = channel.spake(&code, true);
                    let key = spake_key(state, &theirs).unwrap();
                    write(&mut s, says(3, PairMsg::Spake(ours))).await;
                    let Ok(PairMsg::Proof(_)) = receive(&mut s).await else {
                        return;
                    };
                    write(&mut s, says(4, proof(channel.proof(CODE_HOST, &key)))).await;
                    let Ok(PairMsg::Info(_)) = receive(&mut s).await else {
                        return;
                    };
                    write(&mut s, says(5, PairMsg::Info(p.h.info(&p.j)))).await;
                    let _ = receive(&mut s).await;
                };
                (
                    tokio::join!(join_with_code(c, &p.j, &code), host).0,
                    p.j.saved(),
                )
            };
            assert!(began.elapsed() <= LIMIT);
            assert_eq!(result.is_ok(), saved.len() == 1);
            // Only the last message may differ, as the proofs came before it.
            if which % 3 != 2 && !intact && result.is_ok() {
                panic!("seed {seed}, {i}: paired in spite of it");
            }
            if result.is_err() {
                p.h.saved.lock().unwrap().clear();
                p.j.saved.lock().unwrap().clear();
                p.assert_paired(p.by_link(&p.link()).await);
            }
        }
    }

    #[tokio::test]
    async fn our_own_messages_sent_back_are_refused() {
        let p = Pair::new();
        // The SPAKE2 message, as it is and relabelled as the host's.
        for relabel in [false, true] {
            let (c, mut s) = connect(&p.j, &p.h).await;
            let mirror = async {
                let PairMsg::Spake(mut spake) = receive(&mut s).await.unwrap() else {
                    panic!()
                };
                if relabel {
                    spake[0] = b'B';
                }
                send(&mut s, PairMsg::Spake(spake)).await.unwrap();
                if let Ok(ours @ PairMsg::Proof(_)) = receive(&mut s).await {
                    send(&mut s, ours).await.unwrap();
                }
            };
            let (j, ()) = tokio::join!(join_with_code(c, &p.j, "123456"), mirror);
            let why = if relabel {
                PairingError::WrongDevice
            } else {
                PairingError::Unreachable
            };
            assert_eq!(j, Err(why));
        }
        // An honest exchange up to the last step, then the joiner's own proof.
        let (c, mut s) = connect(&p.j, &p.h).await;
        let mirror = async {
            let channel = channel_to(&s, &p.h);
            receive(&mut s).await.unwrap();
            send(&mut s, PairMsg::Spake(channel.spake("123456", true).1))
                .await
                .unwrap();
            let ours = receive_proof(&mut s).await;
            send(&mut s, PairMsg::Proof(ours)).await.unwrap();
        };
        let (j, ()) = tokio::join!(join_with_code(c, &p.j, "123456"), mirror);
        assert_eq!(j, Err(PairingError::WrongDevice));
        // The link proof.
        let (c, mut s) = connect(&p.j, &p.h).await;
        let mirror = async {
            let ours = receive_proof(&mut s).await;
            send(&mut s, PairMsg::Proof(ours)).await.unwrap();
        };
        let link = p.link();
        let (j, ()) = tokio::join!(join_with_link(c, &p.j, &link), mirror);
        assert_eq!(j, Err(PairingError::WrongDevice));
        // The host's SPAKE2 message, sent back to it as a proof.
        let (mut c, s) = connect(&p.j, &p.h).await;
        let mirror = async {
            let spake = channel_of(&c, &p.j).spake("123456", false).1;
            send(&mut c, PairMsg::Spake(spake)).await.unwrap();
            let PairMsg::Spake(theirs) = receive(&mut c).await.unwrap() else {
                panic!()
            };
            send(&mut c, PairMsg::Proof(theirs[1..].to_vec()))
                .await
                .unwrap();
        };
        assert_eq!(
            tokio::join!(p.host(s), mirror).0,
            Err(PairingError::WrongCode)
        );
        p.assert_nothing_saved();
    }

    #[tokio::test]
    async fn bad_spake_points_are_refused() {
        let p = Pair::new();
        let code = p.code();
        let good = Channel([0; 96]).spake("123456", false).1;
        let mut identity = [0; 33];
        (identity[0], identity[1]) = (b'A', 1);
        // y = 2 is not on the curve.
        let mut off_curve = identity;
        off_curve[1] = 2;
        let host_side = [b"B", &good[1..]].concat();
        let long = [&good[..], &[0]].concat();
        for bad in [&off_curve[..], &host_side, &good[..32], &long, &[0]] {
            let (mut c, s) = connect(&p.j, &p.h).await;
            send(&mut c, PairMsg::Spake(bad.to_vec())).await.unwrap();
            assert_eq!(p.host(s).await, Err(PairingError::Unreachable));
            assert_eq!(receive(&mut c).await, fail(PairRefusal::Other));
        }
        assert_eq!(p.code(), code);
        assert_eq!(p.offer.lock().unwrap().wrong_codes, 0);

        // The identity is a real point. It leaves the host's key secret, so the
        // best the joiner can do is guess, and that counts as a try.
        let (mut c, s) = connect(&p.j, &p.h).await;
        let attack = async {
            send(&mut c, PairMsg::Spake(identity.to_vec()))
                .await
                .unwrap();
            let PairMsg::Spake(_) = receive(&mut c).await.unwrap() else {
                panic!()
            };
            let guess = channel_of(&c, &p.j).proof(CODE_JOINER, &[0; 32]);
            send(&mut c, proof(guess)).await.unwrap();
        };
        assert_eq!(
            tokio::join!(p.host(s), attack).0,
            Err(PairingError::WrongCode)
        );

        // The same from a host.
        for (first, why) in [
            (1, PairingError::WrongDevice),
            (2, PairingError::Unreachable),
        ] {
            let mut point = [0; 33];
            (point[0], point[1]) = (b'B', first);
            let (c, mut s) = connect(&p.j, &p.h).await;
            let attack = async {
                receive(&mut s).await.unwrap();
                send(&mut s, PairMsg::Spake(point.to_vec())).await.unwrap();
                if receive(&mut s).await.is_ok() {
                    send(&mut s, PairMsg::Proof(vec![0; 32])).await.unwrap();
                }
            };
            let (j, ()) = tokio::join!(join_with_code(c, &p.j, "123456"), attack);
            assert_eq!(j, Err(why));
        }
        p.assert_nothing_saved();
    }

    #[tokio::test]
    async fn garbage_and_oversized_frames_end_the_exchange() {
        let p = Pair::new();
        let frame = |body: &[u8]| [&(body.len() as u32).to_be_bytes(), body].concat();
        let encoded = |msg| {
            let mut b = BytesMut::new();
            wire::encode_into(&PairEnvelope { msg: Some(msg) }, &mut b);
            b.to_vec()
        };
        let mut bad = vec![
            frame(&[]),
            frame(&[0xff; 40]),
            u32::MAX.to_be_bytes().to_vec(),
            encoded(PairMsg::Info(p.j.info(&p.h))),
            encoded(PairMsg::Fail(PairRefusal::TooManyTries as i32)),
        ];
        for n in 0..100u32 {
            let noise = blake3::hash(&n.to_be_bytes());
            bad.push(frame(&noise.as_bytes()[..n as usize % 33]));
        }
        for bytes in &bad {
            let (mut c, s) = connect(&p.j, &p.h).await;
            let attack = async {
                c.write_all(bytes).await.unwrap();
                c.flush().await.unwrap();
                receive(&mut c).await
            };
            let (h, j) = tokio::join!(p.host(s), attack);
            assert_eq!(
                (h, j),
                (Err(PairingError::Unreachable), fail(PairRefusal::Other))
            );

            // A host that answers with it. `Fail` is the one thing that is heeded.
            let (c, mut s) = connect(&p.j, &p.h).await;
            s.write_all(bytes).await.unwrap();
            s.flush().await.unwrap();
            join_with_link(c, &p.j, &p.link()).await.unwrap_err();
        }
        p.assert_nothing_saved();
        p.assert_paired(p.by_link(&p.link()).await);
    }

    #[tokio::test]
    async fn a_message_over_the_size_limit_is_refused_even_if_it_is_right() {
        let p = Pair::new();
        let (mut c, s) = connect(&p.j, &p.h).await;
        let long = async {
            let ours = channel_of(&c, &p.j).proof(QR_JOINER, &link_key(&p.link().secret));
            send(&mut c, proof(ours)).await.unwrap();
            receive_proof(&mut c).await;
            let name = "x".repeat(wire::MAX_PAIR_FRAME);
            let info = PairInfo {
                name,
                ..p.j.info(&p.h)
            };
            send(&mut c, PairMsg::Info(info)).await.unwrap();
        };
        assert_eq!(
            tokio::join!(p.host(s), long).0,
            Err(PairingError::Unreachable)
        );
        p.assert_nothing_saved();
        p.assert_paired(p.by_link(&p.link()).await);
    }

    #[tokio::test]
    async fn a_full_device_says_so_and_nothing_is_saved() {
        let full = Err(PairingError::TooManyDevices);
        let p = Pair::new();
        p.h.room.store(0, Ordering::Relaxed);
        assert_eq!(p.by_link(&p.link()).await, [full; 2]);
        assert_eq!(p.by_code(&p.code()).await, [full; 2]);
        p.h.room.store(9, Ordering::Relaxed);
        // A full joiner says nothing at all, so the host only sees it leave.
        p.j.room.store(0, Ordering::Relaxed);
        assert_eq!(
            p.by_link(&p.link()).await,
            [Err(PairingError::Unreachable), full]
        );
        assert_eq!(
            p.by_code(&p.code()).await,
            [Err(PairingError::Unreachable), full]
        );
        p.assert_nothing_saved();
        p.j.room.store(9, Ordering::Relaxed);

        // The last place goes while the exchange is under way.
        let (mut c, s) = connect(&p.j, &p.h).await;
        let joiner = async {
            let ours = channel_of(&c, &p.j).proof(QR_JOINER, &link_key(&p.link().secret));
            send(&mut c, proof(ours)).await.unwrap();
            receive_proof(&mut c).await;
            p.h.room.store(0, Ordering::Relaxed);
            send(&mut c, PairMsg::Info(p.j.info(&p.h))).await.unwrap();
            receive(&mut c).await
        };
        assert_eq!(
            tokio::join!(p.host(s), joiner),
            (full, fail(PairRefusal::Full))
        );
        p.assert_nothing_saved();
    }

    #[tokio::test]
    async fn a_device_cannot_pair_with_itself() {
        let p = Pair::new();
        let (c, s) = connect(&p.h, &p.h).await;
        let link = p.link();
        let (h, j) = tokio::join!(p.host(s), join_with_link(c, &p.h, &link));
        assert_eq!(
            (h, j),
            (Err(PairingError::ThisDevice), Err(PairingError::ThisDevice))
        );
        p.assert_nothing_saved();
    }

    #[tokio::test]
    async fn both_ends_agree_on_the_channel_and_each_input_changes_a_proof() {
        let p = Pair::new();
        let (c, s) = connect(&p.j, &p.h).await;
        let ours = channel_of(&c, &p.j).0;
        assert_eq!(
            ours,
            Channel::new(s.get_ref().1, p.h.id(), true).unwrap().1.0
        );
        assert_eq!(
            (&ours[..32], &ours[32..64]),
            (&p.h.id().0[..], &p.j.id().0[..])
        );

        let mut seen = HashSet::new();
        for label in [QR_JOINER, QR_HOST, CODE_JOINER, CODE_HOST] {
            assert!(seen.insert(Channel(ours).proof(label, &[1; 32])));
        }
        assert!(seen.insert(Channel(ours).proof(QR_JOINER, &[2; 32])));
        // The host's key, the joiner's key, the binding.
        for at in [0, 32, 64] {
            let mut other = ours;
            other[at] ^= 1;
            assert!(seen.insert(Channel(other).proof(QR_JOINER, &[1; 32])));
        }
    }

    // The link and the code.

    #[test]
    fn codes_cover_the_whole_range() {
        let mut first = HashSet::new();
        for _ in 0..2_000 {
            let code = random_code();
            assert!(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()));
            first.insert(code.as_bytes()[0]);
        }
        assert_eq!(first.len(), 10);
        let (a, b) = (Offer::new(0), Offer::new(0));
        assert_ne!(a.secret, b.secret);
    }

    fn example() -> (DeviceId, Vec<PathAddr>, String) {
        let key = DeviceId([7; 32]);
        let addrs: Vec<PathAddr> = [
            "192.168.1.4:48653",
            "[fd00::1]:48653",
            "vpn:100.64.1.2:48653",
        ]
        .map(|a| a.parse().unwrap())
        .into();
        let link = Offer::new(0).link(key, &addrs, 1_800_000_000);
        (key, addrs, link)
    }

    #[test]
    fn links_survive_a_round_trip() {
        let (key, addrs, text) = example();
        let link: PairLink = text.parse().unwrap();
        assert_eq!(
            (link.key, &link.addrs, link.expires_unix_s),
            (key, &addrs, 1_800_000_000)
        );
        assert_eq!(link.to_string(), text);
        assert_eq!(format!(" {text}\n").parse(), Ok(link.clone()));
        assert_eq!(format!("{text}&new=thing&v2=x").parse(), Ok(link));

        let none: PairLink = Offer::new(0).link(key, &[], 0).parse().unwrap();
        assert_eq!(none.addrs, []);
        let many: PairLink = Offer::new(0)
            .link(key, &[addrs[1]; 40], u64::MAX)
            .parse()
            .unwrap();
        assert_eq!(many.addrs, [addrs[1]; MAX_ADDRS]);
    }

    #[test]
    fn malformed_links_are_refused() {
        let (_, _, text) = example();
        let bad = |s: &str| assert_eq!(s.parse::<PairLink>(), Err(PairingError::BadLink), "{s}");
        let swap = |from: &str, to: &str| {
            assert!(text.contains(from));
            text.replacen(from, to, 1)
        };
        // Cut anywhere before the last digits.
        let end = text.find("&e=").unwrap() + 3;
        for n in 0..=end {
            bad(&text[..n]);
        }
        for name in ["v", "k", "s", "a", "e"] {
            let field = text[LINK_START.len()..]
                .split('&')
                .find(|f| f.starts_with(name))
                .unwrap();
            bad(&swap(field, "x=y"));
            bad(&format!("{text}&{field}"));
            bad(&swap(field, name));
        }
        bad(&swap("clipsync:", "https:"));
        bad(&swap("pair?", "other?"));
        bad(&swap("v=1", "v=0"));
        bad(&swap("v=1", "v=+1"));
        bad(&swap("v=1", "v="));
        bad(&swap("k=", "k=A"));
        bad(&swap("&s=", "=&s="));
        bad(&swap("&s=", "&s=AAAA"));
        bad(&swap("&s=", "&s=!"));
        bad(&swap("&a=", "&a=,"));
        bad(&swap("&a=", "&a=example.com:1,"));
        bad(&swap("&e=", "&e=+"));
        bad(&swap("&e=", "&e=99999999999999999999"));
        bad(&swap(
            "&a=",
            &format!("&a={}", "1.1.1.1:1,".repeat(MAX_ADDRS)),
        ));
        bad(&format!("{text}&x={}", "y".repeat(MAX_LINK)));
        bad(&format!("{text}&"));
    }

    #[test]
    fn a_newer_link_asks_for_an_update() {
        let (_, _, text) = example();
        let newer = text.replace("v=1&", "v=2&");
        assert_eq!(newer.parse::<PairLink>(), Err(PairingError::NeedsUpdate));
        // Whatever else has changed in it.
        let newer = "clipsync://pair?k=other&v=3";
        assert_eq!(newer.parse::<PairLink>(), Err(PairingError::NeedsUpdate));
    }

    #[test]
    fn debug_output_holds_no_secrets() {
        let mut offer = Offer::new(0);
        offer.code = "918273".into();
        let link: PairLink = offer.link(DeviceId([7; 32]), &[], 0).parse().unwrap();
        let out = format!("{offer:?} {link:?}");
        assert!(!out.contains("918273"));
        assert!(!out.contains(&BASE64URL_NOPAD.encode(&offer.secret)));
        assert!(!out.contains(&format!("{:?}", offer.secret)));
    }
}
