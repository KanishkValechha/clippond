//! A device's key pair. The public key is the device's identity.

use serde::{Deserialize, Serialize};
use std::{fmt, io, path::Path};

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct DeviceId(pub [u8; 32]);

impl DeviceId {
    pub fn from_slice(b: &[u8]) -> Option<Self> {
        b.try_into().ok().map(Self)
    }
    pub fn to_text(self) -> String {
        data_encoding::BASE64URL_NOPAD.encode(&self.0)
    }
    pub fn from_text(s: &str) -> Option<Self> {
        Self::from_slice(&data_encoding::BASE64URL_NOPAD.decode(s.as_bytes()).ok()?)
    }
}
impl fmt::Debug for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_text()[..8])
    }
}
impl From<DeviceId> for String {
    fn from(id: DeviceId) -> Self {
        id.to_text()
    }
}
impl TryFrom<String> for DeviceId {
    type Error = &'static str;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::from_text(&s).ok_or("not a device id")
    }
}

pub struct Identity {
    pub id: DeviceId,
    pub(crate) cert: rustls::pki_types::CertificateDer<'static>,
    key_der: Vec<u8>,
}

impl Identity {
    pub fn generate() -> Self {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ED25519).expect("make a device key");
        Self::from_key(key).expect("a fresh key is valid")
    }

    fn from_key(key: rcgen::KeyPair) -> Result<Self, String> {
        let id = DeviceId::from_slice(key.public_key_raw()).ok_or("not an Ed25519 key")?;
        // Peers pin the key, so what the certificate says does not matter.
        let cert = rcgen::CertificateParams::new(Vec::new())
            .and_then(|p| p.self_signed(&key))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            id,
            cert: cert.der().clone(),
            key_der: key.serialize_der(),
        })
    }

    pub fn from_pkcs8(der: &[u8]) -> Result<Self, String> {
        let der = rustls::pki_types::PrivatePkcs8KeyDer::from(der);
        let key = rcgen::KeyPair::from_pkcs8_der_and_sign_algo(&der, &rcgen::PKCS_ED25519)
            .map_err(|e| e.to_string())?;
        Self::from_key(key)
    }

    pub(crate) fn private_key(&self) -> rustls::pki_types::PrivateKeyDer<'static> {
        rustls::pki_types::PrivatePkcs8KeyDer::from(self.key_der.clone()).into()
    }

    /// Loads the key from a file only the user can read, making it on first use.
    pub fn load_or_create(path: &Path) -> io::Result<Self> {
        match std::fs::read(path) {
            Ok(der) => {
                crate::store::restrict(path)?;
                Self::from_pkcs8(&der).map_err(|e| {
                    io::Error::new(io::ErrorKind::InvalidData, format!("damaged key file: {e}"))
                })
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let id = Self::generate();
                crate::store::write_private(path, &id.key_der)?;
                Ok(id)
            }
            Err(e) => Err(e),
        }
    }
}
