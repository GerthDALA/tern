//! A node's long-lived identity: a self-signed certificate and its key.
//! The certificate's SHA-256 fingerprint is what peers pin.

use std::path::Path;

use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};

use crate::{fsperm, NetError};

pub struct Identity {
    pub cert: CertificateDer<'static>,
    pub key: PrivatePkcs8KeyDer<'static>,
}

impl Identity {
    /// Load `cert.der` / `key.der` from `dir`, generating them on first start.
    pub fn load_or_create(dir: &Path) -> Result<Self, NetError> {
        let cert_path = dir.join("cert.der");
        let key_path = dir.join("key.der");
        if cert_path.exists() && key_path.exists() {
            return Ok(Self {
                cert: CertificateDer::from(std::fs::read(&cert_path)?),
                key: PrivatePkcs8KeyDer::from(std::fs::read(&key_path)?),
            });
        }
        fsperm::create_private_dir(dir)?;
        // The name is irrelevant: peers are authenticated by fingerprint, not by DNS name.
        let ck = rcgen::generate_simple_self_signed(vec!["tern".to_string()])?;
        let cert = ck.cert.der().to_vec();
        let key = ck.signing_key.serialize_der();
        fsperm::write_private(&key_path, &key)?;
        fsperm::write_private(&cert_path, &cert)?;
        Ok(Self {
            cert: CertificateDer::from(cert),
            key: PrivatePkcs8KeyDer::from(key),
        })
    }

    pub fn fingerprint(&self) -> String {
        fingerprint_of(&self.cert)
    }
}

/// `sha256:<lowercase hex>` of the DER certificate.
pub fn fingerprint_of(cert_der: &[u8]) -> String {
    let digest = Sha256::digest(cert_der);
    let mut s = String::from("sha256:");
    for b in digest.iter() {
        s.push_str(&format!("{b:02x}"));
    }
    s
}
