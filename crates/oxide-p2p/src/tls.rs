//! TLS 1.3 with bare ed25519 keys (RFC 7250) in place of certificates, on both sides.
//!
//! The guest accepts only the host's key from the invite. The host accepts any guest who proves
//! a key, and learns the key by it; whether the guest may come in is settled by the invite's
//! secret afterwards.

use crate::identity::{Identity, PublicKey};
use anyhow::{Context, Result};
use quinn_proto::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use rustls::{
    ClientConfig, DigitallySignedStruct, DistinguishedName, Error, ServerConfig, SignatureScheme,
    client::{
        AlwaysResolvesClientRawPublicKeys, Resumption,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    },
    crypto::{WebPkiSupportedAlgorithms, ring as provider, verify_tls13_signature_with_raw_key},
    pki_types::{
        CertificateDer, PrivatePkcs8KeyDer, ServerName, SubjectPublicKeyInfoDer, UnixTime,
    },
    server::{
        AlwaysResolvesServerRawPublicKeys, NoServerSessionStorage,
        danger::{ClientCertVerified, ClientCertVerifier},
    },
    sign::CertifiedKey,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

const ALPN: &[u8] = b"oxide-p2p/1";
/// What stands before the 32 bytes of an ed25519 key in its SubjectPublicKeyInfo.
const SPKI: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

pub(crate) fn host(identity: &Identity) -> Result<QuicServerConfig> {
    let provider = Arc::new(provider::default_provider());
    let verifier = Arc::new(AnyGuest(provider.signature_verification_algorithms));
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(verifier)
        .with_cert_resolver(Arc::new(AlwaysResolvesServerRawPublicKeys::new(own_key(
            identity,
        )?)));
    config.alpn_protocols = vec![ALPN.to_vec()];
    // Every connection proves its keys anew.
    config.send_tls13_tickets = 0;
    config.session_storage = Arc::new(NoServerSessionStorage {});
    QuicServerConfig::try_from(config).context("no cipher suite for QUIC")
}

/// `stranger` is set when somebody else than `host` answers.
pub(crate) fn guest(
    identity: &Identity,
    host: PublicKey,
    stranger: Arc<AtomicBool>,
) -> Result<QuicClientConfig> {
    let provider = Arc::new(provider::default_provider());
    let verifier = Arc::new(OnlyHost {
        host,
        stranger,
        algorithms: provider.signature_verification_algorithms,
    });
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_client_cert_resolver(Arc::new(AlwaysResolvesClientRawPublicKeys::new(own_key(
            identity,
        )?)));
    config.alpn_protocols = vec![ALPN.to_vec()];
    config.enable_sni = false;
    config.resumption = Resumption::disabled();
    QuicClientConfig::try_from(config).context("no cipher suite for QUIC")
}

/// The key a finished handshake proved.
pub(crate) fn peer_key(session: &dyn quinn_proto::crypto::Session) -> Option<PublicKey> {
    let identity = session.peer_identity()?;
    let keys = identity.downcast::<Vec<CertificateDer<'static>>>().ok()?;
    match keys.as_slice() {
        [key] => read_key(key),
        _ => None,
    }
}

fn own_key(identity: &Identity) -> Result<Arc<CertifiedKey>> {
    let der = PrivatePkcs8KeyDer::from(identity.pkcs8());
    let key = provider::sign::any_eddsa_type(&der)?;
    let public = [&SPKI[..], &identity.public().0].concat();
    Ok(Arc::new(CertifiedKey::new(
        vec![CertificateDer::from(public)],
        key,
    )))
}

fn read_key(der: &[u8]) -> Option<PublicKey> {
    let key = der.strip_prefix(&SPKI)?;
    key.try_into().ok().map(PublicKey)
}

fn verify(
    message: &[u8],
    key: &CertificateDer<'_>,
    signature: &DigitallySignedStruct,
    algorithms: &WebPkiSupportedAlgorithms,
) -> Result<HandshakeSignatureValid, Error> {
    let key = SubjectPublicKeyInfoDer::from(key.as_ref());
    verify_tls13_signature_with_raw_key(message, &key, signature, algorithms)
}

fn only_tls13() -> Error {
    Error::General("TLS 1.3 only".into())
}

#[derive(Debug)]
struct OnlyHost {
    host: PublicKey,
    stranger: Arc<AtomicBool>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for OnlyHost {
    fn verify_server_cert(
        &self,
        key: &CertificateDer<'_>,
        others: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if others.is_empty() && read_key(key) == Some(self.host) {
            return Ok(ServerCertVerified::assertion());
        }
        self.stranger.store(true, Ordering::Release);
        Err(Error::General("not the host of the invite".into()))
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(only_tls13())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        key: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify(message, key, signature, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

#[derive(Debug)]
struct AnyGuest(WebPkiSupportedAlgorithms);

impl ClientCertVerifier for AnyGuest {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        key: &CertificateDer<'_>,
        others: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> Result<ClientCertVerified, Error> {
        if others.is_empty() && read_key(key).is_some() {
            return Ok(ClientCertVerified::assertion());
        }
        Err(Error::General("not an ed25519 key".into()))
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(only_tls13())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        key: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify(message, key, signature, &self.0)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}
