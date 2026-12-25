//! What rustls needs to know: whose certificates to believe. Windows is asked, so a Home Assistant with a certificate of
//! the person's own making works once Windows trusts it, and nothing here has a list that grows old.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, Error, SignatureScheme,
};

use crate::win;

/// None when `host` is no name a certificate could have.
pub fn client(host: &str) -> Option<ClientConnection> {
    let name = ServerName::try_from(host.to_owned()).ok()?;
    let config = ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .ok()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Windows))
        .with_no_client_auth();
    ClientConnection::new(Arc::new(config), name).ok()
}

/// As LocalSend's: rustls calls it deprecated for having no key exchange that withstands a quantum computer.
#[allow(deprecated)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

#[derive(Debug)]
struct Windows;

impl ServerCertVerifier for Windows {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        between: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let between: Vec<&[u8]> = between.iter().map(|c| c.as_ref()).collect();
        match win::trusts(certificate, &between, &name.to_str()) {
            true => Ok(ServerCertVerified::assertion()),
            false => {
                let why = CertificateError::ApplicationVerificationFailure;
                Err(Error::InvalidCertificate(why))
            }
        }
    }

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
}

#[cfg(test)]
mod tests {
    use std::net::TcpStream;

    use super::*;
    use crate::net::Trouble;

    /// How it goes to speak with `server` as if it were `name`.
    fn meet(server: &str, name: &str) -> Result<(), Trouble> {
        let mut stream = TcpStream::connect((server, 443)).expect("the internet");
        let mut tls = client(name).unwrap();
        while tls.is_handshaking() {
            tls.complete_io(&mut stream)?;
        }
        Ok(())
    }

    #[test]
    #[ignore = "asks servers on the internet"]
    fn windows_tells_a_good_certificate_from_a_bad_one() {
        assert_eq!(meet("github.com", "github.com"), Ok(()));
        let another = meet("github.com", "wrong.example.com");
        assert_eq!(another, Err(Trouble::Certificate));
        let own = "self-signed.badssl.com";
        assert_eq!(meet(own, own), Err(Trouble::Certificate));
    }
}
