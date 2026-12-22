//! TLS 1.3 with both sides pinned by device key. No certificate authority.

use crate::identity::{DeviceId, Identity};
use rustls::{
    CertificateError, DigitallySignedStruct, DistinguishedName, Error, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{
        CryptoProvider, GetRandomFailed, KeyProvider, SecureRandom, WebPkiSupportedAlgorithms,
        verify_tls13_signature,
    },
    pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime},
    server::{
        ParsedCertificate,
        danger::{ClientCertVerified, ClientCertVerifier},
    },
    sign::SigningKey,
};
use std::{
    collections::HashSet,
    sync::{Arc, RwLock},
};

pub const ALPN_SYNC: &[u8] = b"clipsync/1";
pub const ALPN_PAIR: &[u8] = b"clipsync-pair/1";

/// The devices allowed to connect. Shared with every open listener.
#[derive(Default, Debug)]
pub struct Trust(RwLock<HashSet<DeviceId>>);

impl Trust {
    pub fn set(&self, ids: impl IntoIterator<Item = DeviceId>) {
        *self.0.write().unwrap() = ids.into_iter().collect();
    }
    pub fn contains(&self, id: &DeviceId) -> bool {
        self.0.read().unwrap().contains(id)
    }
}

static SIGNATURES: WebPkiSupportedAlgorithms = WebPkiSupportedAlgorithms {
    all: &[webpki::ring::ED25519],
    mapping: &[(SignatureScheme::ED25519, &[webpki::ring::ED25519])],
};

// Only what devices use: TLS 1.3 and Ed25519 keys. Put together from rustls's
// own parts, because its ready-made *ring* provider is deprecated.
fn provider() -> Arc<CryptoProvider> {
    use rustls::crypto::ring::{cipher_suite::*, kx_group::X25519};
    Arc::new(CryptoProvider {
        // Every device we run on has AES in hardware, and the 128-bit one is
        // fastest.
        cipher_suites: vec![
            TLS13_AES_128_GCM_SHA256,
            TLS13_CHACHA20_POLY1305_SHA256,
            TLS13_AES_256_GCM_SHA384,
        ],
        // The quickest, and nobody can make us work through a slower one.
        kx_groups: vec![X25519],
        signature_verification_algorithms: SIGNATURES,
        secure_random: &DeviceKeys,
        key_provider: &DeviceKeys,
    })
}

#[derive(Debug)]
struct DeviceKeys;

impl SecureRandom for DeviceKeys {
    fn fill(&self, buf: &mut [u8]) -> Result<(), GetRandomFailed> {
        getrandom::fill(buf).map_err(|_| GetRandomFailed)
    }
}

impl KeyProvider for DeviceKeys {
    fn load_private_key(&self, key: PrivateKeyDer<'static>) -> Result<Arc<dyn SigningKey>, Error> {
        match key {
            PrivateKeyDer::Pkcs8(der) => rustls::crypto::ring::sign::any_eddsa_type(&der),
            _ => Err(Error::General("not an Ed25519 key".into())),
        }
    }
}

pub(crate) fn device_of(cert: &CertificateDer<'_>) -> Option<DeviceId> {
    // An Ed25519 key in DER is always this prefix and then the 32-byte key.
    const PREFIX: [u8; 12] = [0x30, 0x2a, 0x30, 5, 6, 3, 0x2b, 0x65, 0x70, 3, 0x21, 0];
    let parsed = ParsedCertificate::try_from(cert).ok()?;
    let spki = parsed.subject_public_key_info();
    DeviceId::from_slice(spki.as_ref().strip_prefix(&PREFIX)?)
}

#[derive(Debug, Clone)]
enum Allow {
    /// Exactly this device.
    Only(DeviceId),
    /// Any paired device.
    Trusted(Arc<Trust>),
    /// Anyone, because pairing proves the rest.
    Pairing,
}

#[derive(Debug)]
struct Verifier {
    allow: Allow,
    provider: Arc<CryptoProvider>,
}

impl Verifier {
    fn check(&self, cert: &CertificateDer<'_>) -> Result<(), Error> {
        let id = device_of(cert).ok_or(CertificateError::BadEncoding)?;
        let ok = match &self.allow {
            Allow::Only(want) => *want == id,
            Allow::Trusted(t) => t.contains(&id),
            Allow::Pairing => true,
        };
        if ok {
            Ok(())
        } else {
            Err(CertificateError::ApplicationVerificationFailure.into())
        }
    }
    // Matching the certificate is not enough. Anyone who has seen it could
    // replay it, so the peer must also sign with the private key.
    fn signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }
}

const TLS12_REFUSED: Error =
    Error::PeerIncompatible(rustls::PeerIncompatible::Tls13RequiredForQuic);

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        self.check(cert).map(|()| ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(TLS12_REFUSED)
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.signature(m, c, d)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }
}

impl ClientCertVerifier for Verifier {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }
    fn verify_client_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> Result<ClientCertVerified, Error> {
        self.check(cert).map(|()| ClientCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(TLS12_REFUSED)
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.signature(m, c, d)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }
}

pub struct Tls {
    provider: Arc<CryptoProvider>,
    cert: CertificateDer<'static>,
    key: PrivateKeyDer<'static>,
    pub(crate) server_sync: Arc<rustls::ServerConfig>,
    pub(crate) server_pair: Arc<rustls::ServerConfig>,
}

impl Tls {
    pub fn new(me: &Identity, trust: Arc<Trust>) -> Self {
        Self::with_key(me.cert.clone(), me.private_key(), trust)
    }

    pub(crate) fn with_key(
        cert: CertificateDer<'static>,
        key: PrivateKeyDer<'static>,
        trust: Arc<Trust>,
    ) -> Self {
        let provider = provider();
        let server = |allow, alpn: &[u8]| {
            let v = Verifier {
                allow,
                provider: provider.clone(),
            };
            let mut c = rustls::ServerConfig::builder_with_provider(provider.clone())
                .with_protocol_versions(&[&rustls::version::TLS13])
                .expect("TLS 1.3 is supported")
                .with_client_cert_verifier(Arc::new(v))
                .with_cert_resolver(single_cert(&provider, &cert, &key));
            c.alpn_protocols = vec![alpn.to_vec()];
            // A removed device must not return through an old session.
            c.send_tls13_tickets = 0;
            c.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
            Arc::new(c)
        };
        let server_sync = server(Allow::Trusted(trust), ALPN_SYNC);
        let server_pair = server(Allow::Pairing, ALPN_PAIR);
        Self {
            provider,
            cert,
            key,
            server_sync,
            server_pair,
        }
    }

    fn client(&self, allow: Allow, alpn: &[u8]) -> Arc<rustls::ClientConfig> {
        let v = Verifier {
            allow,
            provider: self.provider.clone(),
        };
        let mut c = rustls::ClientConfig::builder_with_provider(self.provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .expect("TLS 1.3 is supported")
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(v))
            .with_client_cert_resolver(single_cert(&self.provider, &self.cert, &self.key));
        c.alpn_protocols = vec![alpn.to_vec()];
        c.resumption = rustls::client::Resumption::disabled();
        c.enable_sni = false;
        Arc::new(c)
    }

    pub(crate) fn client_sync(&self, peer: DeviceId) -> Arc<rustls::ClientConfig> {
        self.client(Allow::Only(peer), ALPN_SYNC)
    }
    /// `peer` is known when pairing by QR code and unknown when typing a code.
    pub(crate) fn client_pair(&self, peer: Option<DeviceId>) -> Arc<rustls::ClientConfig> {
        self.client(peer.map_or(Allow::Pairing, Allow::Only), ALPN_PAIR)
    }
}

pub(crate) fn server_name() -> ServerName<'static> {
    ServerName::try_from("clipsync").expect("a valid name")
}

fn single_cert(
    provider: &CryptoProvider,
    cert: &CertificateDer<'static>,
    key: &PrivateKeyDer<'static>,
) -> Arc<rustls::sign::SingleCertAndKey> {
    // Built by hand rather than checked for a match, so a test can present
    // somebody else's certificate with the wrong key.
    let key = provider
        .key_provider
        .load_private_key(key.clone_key())
        .expect("a usable key");
    Arc::new(rustls::sign::SingleCertAndKey::from(
        rustls::sign::CertifiedKey::new(vec![cert.clone()], key),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::{
        ClientConfig, HandshakeKind, ServerConfig,
        client::Resumption,
        server::ServerSessionMemoryCache,
        version::{TLS12, TLS13},
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_rustls::{TlsAcceptor, TlsConnector};

    struct Device {
        key: Identity,
        tls: Tls,
    }

    /// A device that trusts `trust`.
    fn device(key: Identity, trust: &[DeviceId]) -> Device {
        let trusted = Trust::default();
        trusted.set(trust.iter().copied());
        Device {
            tls: Tls::new(&key, Arc::new(trusted)),
            key,
        }
    }

    /// Two devices, client first, that trust each other.
    fn friends() -> (Device, Device) {
        let (c, s) = (Identity::generate(), Identity::generate());
        let (ci, si) = (c.id, s.id);
        (device(c, &[si]), device(s, &[ci]))
    }

    /// Connects, and passes a byte each way so that both sides have judged the
    /// other. Gives what each side made of it, client first.
    async fn meet(
        client: Arc<ClientConfig>,
        server: Arc<ServerConfig>,
    ) -> (Result<HandshakeKind, String>, Result<HandshakeKind, String>) {
        let (a, b) = tokio::io::duplex(16 << 10);
        let client = async {
            let mut s = TlsConnector::from(client).connect(server_name(), a).await?;
            s.write_all(b"c").await?;
            s.flush().await?;
            assert_eq!(s.read_u8().await?, b's');
            Ok(s.get_ref().1.handshake_kind().unwrap())
        };
        let server = async {
            let mut s = TlsAcceptor::from(server).accept(b).await?;
            s.write_all(b"s").await?;
            s.flush().await?;
            assert_eq!(s.read_u8().await?, b'c');
            Ok(s.get_ref().1.handshake_kind().unwrap())
        };
        let text = |e: std::io::Error| e.to_string();
        let (c, s) = tokio::join!(client, server);
        (c.map_err(text), s.map_err(text))
    }

    /// P-384, the library's first choice, takes several times as long.
    #[tokio::test]
    async fn the_quickest_key_exchange_is_used() {
        let (c, s) = friends();
        let (a, b) = tokio::io::duplex(16 << 10);
        let client = TlsConnector::from(c.tls.client_sync(s.key.id));
        let server = TlsAcceptor::from(s.tls.server_sync.clone());
        let (c, s) = tokio::join!(client.connect(server_name(), a), server.accept(b));
        let (c, s) = (c.unwrap(), s.unwrap());
        let used = [
            c.get_ref().1.negotiated_key_exchange_group(),
            s.get_ref().1.negotiated_key_exchange_group(),
        ];
        assert!(
            used.iter()
                .all(|g| g.unwrap().name() == rustls::NamedGroup::X25519)
        );
    }

    fn assert_refused<T: std::fmt::Debug>(r: Result<T, String>, why: &str) {
        let e = r.unwrap_err();
        assert!(e.contains(why), "refused for another reason: {e}");
    }

    const REFUSED: &str = "ApplicationVerificationFailure";

    #[tokio::test]
    async fn paired_devices_connect_and_nobody_else_does() {
        let (c, s) = friends();
        let (rc, rs) = meet(c.tls.client_sync(s.key.id), s.tls.server_sync.clone()).await;
        assert_eq!((rc, rs), (Ok(HandshakeKind::Full), Ok(HandshakeKind::Full)));

        // The server does not know this key.
        let stranger = device(Identity::generate(), &[s.key.id]);
        let r = meet(
            stranger.tls.client_sync(s.key.id),
            s.tls.server_sync.clone(),
        )
        .await;
        assert_refused(r.1, REFUSED);
        r.0.unwrap_err();

        // It is not the server the client asked for, though it is trusted.
        let r = meet(
            c.tls.client_sync(Identity::generate().id),
            s.tls.server_sync.clone(),
        )
        .await;
        assert_refused(r.0, REFUSED);
        r.1.unwrap_err();
        let r = meet(c.tls.client_pair(Some(c.key.id)), s.tls.server_pair.clone()).await;
        assert_refused(r.0, REFUSED);
    }

    #[tokio::test]
    async fn a_removed_device_is_refused_at_once() {
        let (c, s) = (Identity::generate(), Identity::generate());
        let trust = Arc::new(Trust::default());
        trust.set([c.id]);
        let (client, server) = (device(c, &[]), Tls::new(&s, trust.clone()));
        let config = client.tls.client_sync(s.id);
        meet(config.clone(), server.server_sync.clone())
            .await
            .1
            .unwrap();
        trust.set([]);
        assert_refused(meet(config, server.server_sync.clone()).await.1, REFUSED);
    }

    #[tokio::test]
    async fn the_right_certificate_with_the_wrong_key_is_refused() {
        let (c, s) = friends();
        let forge = |cert: &Identity| {
            let trust = Trust::default();
            trust.set([c.key.id, s.key.id]);
            let wrong = Identity::generate().private_key();
            Tls::with_key(cert.cert.clone(), wrong, Arc::new(trust))
        };
        let (as_client, as_server) = (forge(&c.key), forge(&s.key));
        for (config, server) in [
            (as_client.client_sync(s.key.id), &s.tls.server_sync),
            (as_client.client_pair(None), &s.tls.server_pair),
        ] {
            assert_refused(meet(config, server.clone()).await.1, "BadSignature");
        }
        for (config, server) in [
            (c.tls.client_sync(s.key.id), &as_server.server_sync),
            (c.tls.client_pair(Some(s.key.id)), &as_server.server_pair),
            (c.tls.client_pair(None), &as_server.server_pair),
        ] {
            assert_refused(meet(config, server.clone()).await.0, "BadSignature");
        }
    }

    #[tokio::test]
    async fn a_client_without_a_certificate_is_refused() {
        let (c, s) = friends();
        for (alpn, server) in [
            (ALPN_SYNC, &s.tls.server_sync),
            (ALPN_PAIR, &s.tls.server_pair),
        ] {
            let v = Verifier {
                allow: Allow::Pairing,
                provider: c.tls.provider.clone(),
            };
            let mut config = ClientConfig::builder_with_provider(c.tls.provider.clone())
                .with_protocol_versions(&[&TLS13])
                .unwrap()
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(v))
                .with_no_client_auth();
            config.alpn_protocols = vec![alpn.to_vec()];
            assert_refused(
                meet(Arc::new(config), server.clone()).await.1,
                "no certificates",
            );
        }
    }

    #[tokio::test]
    async fn pairing_and_syncing_do_not_mix() {
        let (c, s) = friends();
        let r = meet(c.tls.client_pair(Some(s.key.id)), s.tls.server_sync.clone()).await;
        assert!(r.0.is_err() && r.1.is_err());
        let r = meet(c.tls.client_sync(s.key.id), s.tls.server_pair.clone()).await;
        assert!(r.0.is_err() && r.1.is_err());
    }

    #[tokio::test]
    async fn neither_side_resumes_a_session() {
        let (c, s) = friends();
        // The same configs with resumption switched on, which is rustls's default.
        let eager_client = |config: Arc<ClientConfig>| {
            let mut config = (*config).clone();
            config.resumption = Resumption::in_memory_sessions(8);
            Arc::new(config)
        };
        let eager_server = |config: &ServerConfig| {
            let mut config = config.clone();
            config.send_tls13_tickets = 2;
            config.session_storage = ServerSessionMemoryCache::new(8);
            Arc::new(config)
        };
        for (client, server) in [
            (c.tls.client_sync(s.key.id), &s.tls.server_sync),
            (c.tls.client_pair(None), &s.tls.server_pair),
        ] {
            let second = async |client: Arc<ClientConfig>, server: Arc<ServerConfig>| {
                meet(client.clone(), server.clone()).await.0.unwrap();
                meet(client, server).await.0.unwrap()
            };
            let (client_on, server_on) = (eager_client(client.clone()), eager_server(server));
            // It takes both sides, and this shows the test would notice.
            let both = second(client_on.clone(), server_on.clone()).await;
            assert_eq!(both, HandshakeKind::Resumed);
            assert_eq!(second(client, server_on).await, HandshakeKind::Full);
            assert_eq!(second(client_on, server.clone()).await, HandshakeKind::Full);
        }
    }

    #[tokio::test]
    async fn tls_1_2_is_refused_both_ways() {
        let (c, s) = friends();
        // Only what TLS 1.2 needs is added.
        let old = |p: &CryptoProvider| {
            let mut p = p.clone();
            let suite = rustls::crypto::ring::cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256;
            p.cipher_suites.push(suite);
            Arc::new(p)
        };
        let anyone = |p: &Arc<CryptoProvider>| {
            Arc::new(Verifier {
                allow: Allow::Pairing,
                provider: p.clone(),
            })
        };
        let p = old(&c.tls.provider);
        let mut client = ClientConfig::builder_with_provider(p.clone())
            .with_protocol_versions(&[&TLS12])
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(anyone(&p))
            .with_client_cert_resolver(single_cert(&p, &c.tls.cert, &c.tls.key));
        let mut server = ServerConfig::builder_with_provider(p.clone())
            .with_protocol_versions(&[&TLS12])
            .unwrap()
            .with_client_cert_verifier(anyone(&p))
            .with_cert_resolver(single_cert(&p, &s.tls.cert, &s.tls.key));
        for (alpn, ours, theirs) in [
            (ALPN_SYNC, &s.tls.server_sync, c.tls.client_sync(s.key.id)),
            (ALPN_PAIR, &s.tls.server_pair, c.tls.client_pair(None)),
        ] {
            client.alpn_protocols = vec![alpn.to_vec()];
            server.alpn_protocols = vec![alpn.to_vec()];
            assert_refused(meet(client.clone().into(), ours.clone()).await.1, "Tls1");
            assert_refused(
                meet(theirs, server.clone().into()).await.0,
                "ProtocolVersion",
            );
        }
        // And if a version check were ever lost, the signature is refused too.
        let r = meet(client.into(), server.into()).await;
        assert_refused(r.0, "Tls13RequiredForQuic");
    }

    #[test]
    fn only_an_ed25519_certificate_names_a_device() {
        let id = Identity::generate();
        assert_eq!(device_of(&id.cert), Some(id.id));
        let other = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
        let cert = rcgen::CertificateParams::new(Vec::new())
            .unwrap()
            .self_signed(&other)
            .unwrap();
        assert_eq!(device_of(cert.der()), None);
        assert_eq!(device_of(&CertificateDer::from(vec![0x30, 0])), None);
    }
}
