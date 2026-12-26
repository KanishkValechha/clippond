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
