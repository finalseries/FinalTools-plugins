//! Who this device is to the others, and the encryption between them. A device is known by the SHA-256 of a certificate it
//! made itself, its fingerprint: nobody vouches for it, but nobody else can show that one either.

use std::sync::Arc;

use ring::digest::{digest, SHA256};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, DistinguishedName, Error, ServerConfig,
    SignatureScheme,
};
use serde::{Deserialize, Serialize};

/// The key and the certificate, as they are kept.
#[derive(Clone, Serialize, Deserialize)]
pub struct Identity {
    key: Vec<u8>,
    certificate: Vec<u8>,
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02X}")).collect()
}

/// As the protocol writes it: in capitals.
pub fn fingerprint(certificate: &[u8]) -> String {
    hex(digest(&SHA256, certificate).as_ref())
}

/// 128 bits that nobody can guess.
pub fn secret() -> String {
    let mut bytes = [0; 16];
    let random = ring::rand::SystemRandom::new();
    // It fails only on a system that has no random numbers at all.
    ring::rand::SecureRandom::fill(&random, &mut bytes).expect("random numbers");
    hex(&bytes)
}

impl Identity {
    pub fn new() -> Option<Identity> {
        let key = rcgen::KeyPair::generate().ok()?;
        let mut about = rcgen::CertificateParams::default();
        // Every device has this name, so it tells nothing.
        let name = rcgen::DnType::CommonName;
        about.distinguished_name = rcgen::DistinguishedName::new();
        about.distinguished_name.push(name, "LocalSend User");
        let certificate = about.self_signed(&key).ok()?;
        Some(Identity {
            key: key.serialize_der(),
            certificate: certificate.der().to_vec(),
        })
    }

    /// As it was kept; none when that is no key with its certificate.
    pub fn read(kept: &[u8]) -> Option<Identity> {
        let identity: Identity = serde_json::from_slice(kept).ok()?;
        identity.server().is_some().then_some(identity)
    }

    pub fn write(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    pub fn fingerprint(&self) -> String {
        fingerprint(&self.certificate)
    }

    fn pair(&self) -> (Vec<CertificateDer<'static>>, PrivateKeyDer<'static>) {
        let key = PrivatePkcs8KeyDer::from(self.key.clone());
        (vec![self.certificate.clone().into()], key.into())
    }

    /// For the devices that send to this one. One without a certificate of its own is served too: older LocalSend programs
    /// have none to show.
    pub fn server(&self) -> Option<Arc<ServerConfig>> {
        let (certificate, key) = self.pair();
        let config = ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .ok()?
            .with_client_cert_verifier(Arc::new(Peer(None)))
            .with_single_cert(certificate, key)
            .ok()?;
        Some(Arc::new(config))
    }

    /// For one that this one sends to. With `only`, nothing is said to a device of another fingerprint.
    pub fn client(&self, only: Option<&str>) -> Option<Arc<ClientConfig>> {
        let (certificate, key) = self.pair();
        let peer = Peer(only.map(str::to_ascii_uppercase));
        let config = ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .ok()?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(peer))
            .with_client_auth_cert(certificate, key)
            .ok()?;
        Some(Arc::new(config))
    }
}

/// `ring`, since rcgen and the checksums use it too. rustls calls it deprecated because it has no key exchange that would
/// withstand a quantum computer; what goes over the local network is not worth keeping for one.
#[allow(deprecated)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Takes any certificate, or only the one of this fingerprint. That the other device has its key is always checked, by the
/// signature: without that a certificate, which everybody may see, would say nothing.
#[derive(Debug)]
struct Peer(Option<String>);

impl Peer {
    fn takes(&self, certificate: &CertificateDer<'_>) -> Result<(), Error> {
        match &self.0 {
            Some(only) if *only != fingerprint(certificate) => {
                let why = CertificateError::ApplicationVerificationFailure;
                Err(Error::InvalidCertificate(why))
            }
            _ => Ok(()),
        }
    }
}

/// Whether a connection failed because another device was there.
pub fn is_another(e: &std::io::Error) -> bool {
    let inner = e.get_ref().and_then(|e| e.downcast_ref::<Error>());
    let why = CertificateError::ApplicationVerificationFailure;
    inner == Some(&Error::InvalidCertificate(why))
}

macro_rules! signatures {
    () => {
        fn verify_tls12_signature(
            &self,
            message: &[u8],
            certificate: &CertificateDer<'_>,
            signed: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            let algorithms = provider().signature_verification_algorithms;
            verify_tls12_signature(message, certificate, signed, &algorithms)
        }

        fn verify_tls13_signature(
            &self,
            message: &[u8],
            certificate: &CertificateDer<'_>,
            signed: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            let algorithms = provider().signature_verification_algorithms;
            verify_tls13_signature(message, certificate, signed, &algorithms)
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            provider()
                .signature_verification_algorithms
                .supported_schemes()
        }
    };
}

impl ServerCertVerifier for Peer {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        self.takes(certificate)?;
        Ok(ServerCertVerified::assertion())
    }

    signatures!();
}

impl ClientCertVerifier for Peer {
    fn client_auth_mandatory(&self) -> bool {
        false
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        certificate: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> Result<ClientCertVerified, Error> {
        self.takes(certificate)?;
        Ok(ClientCertVerified::assertion())
    }

    signatures!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_identity_stays_the_same_when_it_is_kept() {
        let made = Identity::new().unwrap();
        let read = Identity::read(&made.write()).unwrap();
        assert_eq!(read.fingerprint(), made.fingerprint());
        assert_eq!(made.fingerprint().len(), 64);
        assert_ne!(made.fingerprint(), Identity::new().unwrap().fingerprint());
        assert!(Identity::read(b"{}").is_none());
        let broken = Identity {
            key: vec![1],
            ..made
        };
        assert!(Identity::read(&broken.write()).is_none());
    }

    #[test]
    fn a_secret_is_another_one_each_time() {
        assert_eq!(secret().len(), 32);
        assert_ne!(secret(), secret());
    }
}
