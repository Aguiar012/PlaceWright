//! How each end of the coordinator's HTTPS is set up: the client trusts the game key,
//! and for a coordinator with a domain name a public authority's certificate too unless
//! the game is locked down; and the server serves a certificate.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, RootCertStore, SignatureScheme};

use crate::{GamePublicKey, KeyPin};

/// The protocol named in the handshake: HTTP/1.1, the one both ends speak.
pub const HTTP1: &[u8] = b"http/1.1";

/// The crypto both ends use: `ring`, as the QUIC transport does.
#[expect(
    deprecated,
    reason = "ring is the provider the spikes proved; post-quantum key exchange is a later choice"
)]
pub fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Accepts a coordinator whose certificate holds the key pinned, whatever name and dates
/// it carries. If it is given public authorities it also accepts, for a coordinator
/// reached by a domain name, a certificate that one of them issued for that name and that
/// is valid now. Either way it checks the handshake's signature with the certificate's
/// key, so only the holder of its private half can answer.
#[derive(Debug)]
pub struct CoordinatorVerifier {
    pin: KeyPin,
    public: Option<Arc<WebPkiServerVerifier>>,
    provider: Arc<CryptoProvider>,
}

impl CoordinatorVerifier {
    /// Accepts the key pinned and nothing else.
    pub fn pinned(pin: KeyPin) -> CoordinatorVerifier {
        CoordinatorVerifier {
            pin,
            public: None,
            provider: provider(),
        }
    }

    /// Accepts the game key, or what one of `authorities` vouches for.
    pub fn key_or_public(
        key: GamePublicKey,
        authorities: RootCertStore,
    ) -> Result<CoordinatorVerifier, String> {
        let provider = provider();
        let public =
            WebPkiServerVerifier::builder_with_provider(Arc::new(authorities), provider.clone())
                .build()
                .map_err(|error| format!("cannot use the public authorities: {error}"))?;
        Ok(CoordinatorVerifier {
            pin: KeyPin::Key(key),
            public: Some(public),
            provider,
        })
    }
}

/// The public authorities browsers trust, as Mozilla lists them.
pub fn public_authorities() -> RootCertStore {
    RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned())
}

impl ServerCertVerifier for CoordinatorVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let certificate = webpki::EndEntityCert::try_from(end_entity)
            .map_err(|_| rustls::Error::InvalidCertificate(CertificateError::BadEncoding))?;
        if self
            .pin
            .holds(certificate.subject_public_key_info().as_ref())
        {
            return Ok(ServerCertVerified::assertion());
        }
        // An address without a name is proved by the game key alone.
        let refusal = match (&self.public, server_name) {
            (Some(public), ServerName::DnsName(name)) => {
                let checked = public.verify_server_cert(
                    end_entity,
                    intermediates,
                    server_name,
                    ocsp_response,
                    now,
                );
                match checked {
                    Ok(verified) => return Ok(verified),
                    Err(error) => NotTheGame {
                        public: Some(why_not_public(name.as_ref(), &error)),
                    },
                }
            }
            _ => NotTheGame { public: None },
        };
        Err(rustls::Error::InvalidCertificate(CertificateError::Other(
            rustls::OtherError(Arc::new(refusal)),
        )))
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls12_signature(message, cert, dss, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, cert, dss, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Words for what a certificate lacks to be a public one for `name`.
fn why_not_public(name: &str, error: &rustls::Error) -> String {
    use CertificateError as E;
    let rustls::Error::InvalidCertificate(error) = error else {
        return error.to_string();
    };
    match error {
        E::Expired | E::ExpiredContext { .. } => "it has expired".to_owned(),
        E::NotValidYet | E::NotValidYetContext { .. } => {
            "it is not valid yet, or this computer's clock is wrong".to_owned()
        }
        E::NotValidForName | E::NotValidForNameContext { .. } => {
            format!("it is for another name than {name}")
        }
        // The other is of one that only bears an authority's name.
        E::UnknownIssuer | E::BadSignature => "no public authority issued it".to_owned(),
        E::Revoked => "it has been revoked".to_owned(),
        other => format!("it is not a good one ({other})"),
    }
}

/// Why a coordinator is refused: its certificate holds another key than the game's, and
/// is not one that would do instead.
#[derive(Debug)]
pub struct NotTheGame {
    /// Why it is no public certificate for the coordinator's name, where one would do.
    public: Option<String>,
}

impl std::fmt::Display for NotTheGame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("its certificate does not hold this game's key")?;
        match &self.public {
            None => f.write_str(
                ": it is not this game's server, or the game key given is not the one this \
                 server keeps",
            ),
            Some(why) => write!(
                f,
                ", and is not a public authority's for this server either: {why}"
            ),
        }
    }
}

impl std::error::Error for NotTheGame {}

/// A client's TLS set-up that trusts the key pinned and nothing else.
pub fn pinned_client_config(pin: KeyPin) -> Result<Arc<rustls::ClientConfig>, String> {
    client_config(CoordinatorVerifier::pinned(pin))
}

/// A client's TLS set-up that trusts what `verifier` accepts.
pub fn client_config(verifier: CoordinatorVerifier) -> Result<Arc<rustls::ClientConfig>, String> {
    let mut config = rustls::ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|error| error.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    config.alpn_protocols = vec![HTTP1.to_vec()];
    Ok(Arc::new(config))
}

/// The coordinator's TLS set-up, serving `chain` (its certificate first) with `key`.
pub fn server_config(
    chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
) -> Result<Arc<rustls::ServerConfig>, String> {
    let mut config = rustls::ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|error| error.to_string())?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(|error| format!("cannot serve that certificate: {error}"))?;
    config.alpn_protocols = vec![HTTP1.to_vec()];
    Ok(Arc::new(config))
}

/// Reads a certificate chain and its private key from PEM files, as a public
/// authority gives them.
pub fn read_certificate_files(
    certificate: &str,
    key: &str,
) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>), String> {
    use rustls::pki_types::pem::PemObject;
    let bytes = std::fs::read(certificate)
        .map_err(|error| format!("cannot read `{certificate}`: {error}"))?;
    let chain = CertificateDer::pem_slice_iter(&bytes)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("cannot read `{certificate}`: {error}"))?;
    if chain.is_empty() {
        return Err(format!("`{certificate}` holds no certificate"));
    }
    let bytes = std::fs::read(key).map_err(|error| format!("cannot read `{key}`: {error}"))?;
    let key = PrivateKeyDer::from_pem_slice(&bytes)
        .map_err(|error| format!("cannot read the private key in `{key}`: {error}"))?;
    Ok((chain, key))
}
