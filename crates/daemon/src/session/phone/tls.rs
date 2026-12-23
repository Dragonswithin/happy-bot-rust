//! The computer's key and the encrypted session with a phone (docs/PHONE.md).
//!
//! TLS 1.3 with a certificate on both sides. Certificates are self-signed and only
//! the hash of their public key counts. The private key is `phones/computer.key`,
//! PKCS #8 in a 0600 file, made on first use. The certificate is made anew at each
//! start. The hub's `Admission` is asked inside the handshake, so an unknown key is refused
//! before any request is read. Session tickets are off: a resumed session would
//! skip that question and outlive the removal of a phone.
use super::{
    super::{
        api::{Fault, Result},
        store as files,
    },
    Admission,
    store::{self, Pin},
};
use rcgen::{CertificateParams, DnType, KeyPair, PKCS_ECDSA_P256_SHA256};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tokio_rustls::{
    TlsAcceptor,
    rustls::{
        CertificateError, ClientConfig, DigitallySignedStruct, DistinguishedName, Error,
        ServerConfig, SignatureScheme,
        client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        crypto::{CryptoProvider, aws_lc_rs, verify_tls13_signature},
        pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime},
        server::{
            NoServerSessionStorage, ParsedCertificate,
            danger::{ClientCertVerified, ClientCertVerifier},
        },
        version::TLS13,
    },
};

pub(super) type Asked = dyn Fn(&Pin) -> Admission + Send + Sync;

pub(super) struct Identity {
    key: PrivatePkcs8KeyDer<'static>,
    certificate: CertificateDer<'static>,
    pub pin: Pin,
}
fn unusable() -> Fault {
    Fault::new(
        "storage",
        "The computer's key for phones is unreadable. The original file has been kept.",
    )
}
pub(super) fn pin_of(certificate: &CertificateDer<'_>) -> std::result::Result<Pin, Error> {
    let parsed = ParsedCertificate::try_from(certificate)?;
    Ok(Pin(Sha256::digest(
        parsed.subject_public_key_info().as_ref(),
    )
    .into()))
}
impl Identity {
    /// Reads the computer's key, making it on first use.
    pub fn open() -> Result<Self> {
        let path = store::folder().join("computer.key");
        let key = match files::bytes(&path, 4096).map_err(|_| files::storage())? {
            Some(data) => {
                KeyPair::try_from(&PrivatePkcs8KeyDer::from(data)).map_err(|_| unusable())?
            }
            None => {
                let made = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)
                    .map_err(|_| Fault::failed("Could not make a key for this computer."))?;
                files::replace(&path, made.serialized_der())?;
                made
            }
        };
        Self::new(&key)
    }
    fn new(key: &KeyPair) -> Result<Self> {
        let mut params =
            CertificateParams::new(vec!["happybot.link".to_owned()]).map_err(|_| unusable())?;
        params
            .distinguished_name
            .push(DnType::CommonName, "Happy Bot");
        let certificate = params.self_signed(key).map_err(|_| unusable())?;
        let certificate = certificate.der().clone();
        Ok(Self {
            pin: pin_of(&certificate).map_err(|_| unusable())?,
            certificate,
            key: PrivatePkcs8KeyDer::from(key.serialized_der().to_vec()),
        })
    }
    pub fn acceptor(&self, admits: Arc<Asked>) -> Result<TlsAcceptor> {
        let provider = Arc::new(aws_lc_rs::default_provider());
        let build = || -> std::result::Result<ServerConfig, Error> {
            let mut config = ServerConfig::builder_with_provider(provider.clone())
                .with_protocol_versions(&[&TLS13])?
                .with_client_cert_verifier(Arc::new(PhoneKeys {
                    admits,
                    provider: provider.clone(),
                }))
                .with_single_cert(
                    vec![self.certificate.clone()],
                    PrivateKeyDer::Pkcs8(self.key.clone_key()),
                )?;
            config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
            config.send_tls13_tickets = 0;
            config.session_storage = Arc::new(NoServerSessionStorage {});
            Ok(config)
        };
        build()
            .map(|config| TlsAcceptor::from(Arc::new(config)))
            .map_err(|_| unusable())
    }
}

/// What a handshake with another key than the expected one says.
pub(super) const OTHER_KEY: &str = "the key is another one";
/// A client that accepts one key and no other. Names and dates mean nothing.
pub(super) fn only(pin: &Pin) -> Result<ClientConfig> {
    let provider = Arc::new(aws_lc_rs::default_provider());
    Ok(ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&TLS13])
        .map_err(|_| unusable())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(OnlyKey {
            pin: *pin,
            provider,
        }))
        .with_no_client_auth())
}
struct OnlyKey {
    pin: Pin,
    provider: Arc<CryptoProvider>,
}
impl std::fmt::Debug for OnlyKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OnlyKey")
    }
}
impl ServerCertVerifier for OnlyKey {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, Error> {
        if pin_of(end_entity)? == self.pin {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(Error::General(OTHER_KEY.into()))
        }
    }
    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        Err(Error::General("TLS 1.2 is not offered".into()))
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

struct PhoneKeys {
    admits: Arc<Asked>,
    provider: Arc<CryptoProvider>,
}
impl std::fmt::Debug for PhoneKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PhoneKeys")
    }
}
impl ClientCertVerifier for PhoneKeys {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }
    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> std::result::Result<ClientCertVerified, Error> {
        match (self.admits)(&pin_of(end_entity)?) {
            Admission::Yes => Ok(ClientCertVerified::assertion()),
            // Reaches the phone as the alert `access_denied`: it has been removed.
            Admission::Unknown => Err(Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            )),
            // Another alert, so that a phone does not forget its pairing over a pause.
            Admission::NotNow => Err(Error::General("phone access is not available".into())),
        }
    }
    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        Err(Error::General("TLS 1.2 is not offered".into()))
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ECDSA_NISTP256_SHA256]
    }
}
