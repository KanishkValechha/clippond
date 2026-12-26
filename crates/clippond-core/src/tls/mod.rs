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

pub const ALPN_SYNC: &[u8] = b"clippond/1";
pub const ALPN_PAIR: &[u8] = b"clippond-pair/1";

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
    ServerName::try_from("clippond").expect("a valid name")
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
mod tests;
