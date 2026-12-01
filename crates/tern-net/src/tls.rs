//! Mutual TLS with certificate pinning.
//!
//! Neither side checks a CA chain or a DNS name. Instead both sides accept a
//! peer certificate only if its SHA-256 fingerprint is listed in `peers.toml`.
//! The handshake signature is still verified with the real crypto provider, so
//! the peer must hold the private key matching the pinned certificate.

use std::{sync::Arc, time::Duration};

use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{CryptoProvider, WebPkiSupportedAlgorithms},
    pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime},
    server::danger::{ClientCertVerified, ClientCertVerifier},
    DigitallySignedStruct, DistinguishedName, SignatureScheme,
};

use crate::{
    identity::{fingerprint_of, Identity},
    NetError, TrustStore,
};

pub const ALPN: &[u8] = b"tern/1";

fn check_pinned(
    trust: &TrustStore,
    end_entity: &CertificateDer<'_>,
    intermediates: &[CertificateDer<'_>],
) -> Result<(), rustls::Error> {
    if !intermediates.is_empty() {
        return Err(rustls::Error::General("unexpected cert chain".into()));
    }
    let fp = fingerprint_of(end_entity);
    if trust.name_for(&fp).is_some() {
        Ok(())
    } else {
        Err(rustls::Error::General(format!(
            "certificate {fp} is not in peers.toml"
        )))
    }
}

#[derive(Debug)]
struct Pinned {
    trust: Arc<TrustStore>,
    algs: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        check_pinned(&self.trust, end_entity, intermediates)?;
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

impl ClientCertVerifier for Pinned {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        check_pinned(&self.trust, end_entity, intermediates)?;
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

pub fn build_configs(
    id: &Identity,
    trust: Arc<TrustStore>,
) -> Result<(quinn::ServerConfig, quinn::ClientConfig), NetError> {
    // Explicit provider: no reliance on a process-wide default (no CryptoProvider panic).
    let provider: Arc<CryptoProvider> = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = Arc::new(Pinned {
        trust,
        algs: provider.signature_verification_algorithms,
    });
    let key = || PrivateKeyDer::Pkcs8(id.key.clone_key());

    let mut server = rustls::ServerConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(verifier.clone())
        .with_single_cert(vec![id.cert.clone()], key())?;
    server.alpn_protocols = vec![ALPN.to_vec()];

    // `dangerous()` is rustls' name for "custom verifier"; ours pins fingerprints
    // and still checks the handshake signature. It never accepts unknown certs.
    let mut client = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_client_auth_cert(vec![id.cert.clone()], key())?;
    client.alpn_protocols = vec![ALPN.to_vec()];

    let mut transport = quinn::TransportConfig::default();
    transport.keep_alive_interval(Some(Duration::from_secs(2)));
    transport.max_idle_timeout(Some(
        Duration::from_secs(6)
            .try_into()
            .map_err(|_| NetError::Config("idle timeout".into()))?,
    ));
    transport.max_concurrent_bidi_streams(4u8.into());
    transport.max_concurrent_uni_streams(0u8.into());
    let transport = Arc::new(transport);

    let mut server_cfg = quinn::ServerConfig::with_crypto(Arc::new(
        QuicServerConfig::try_from(server)
            .map_err(|e| NetError::Config(format!("quic server config: {e}")))?,
    ));
    server_cfg.transport_config(transport.clone());
    let mut client_cfg = quinn::ClientConfig::new(Arc::new(
        QuicClientConfig::try_from(client)
            .map_err(|e| NetError::Config(format!("quic client config: {e}")))?,
    ));
    client_cfg.transport_config(transport);
    Ok((server_cfg, client_cfg))
}
