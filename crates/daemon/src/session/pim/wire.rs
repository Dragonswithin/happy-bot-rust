//! The byte stream under the mail protocols (`imap`, `smtp`).
//!
//! Like the reference, mail travels only over TLS: implicit (`ssl`) from the
//! first byte, or upgraded (`starttls`) after the protocol's own STARTTLS
//! exchange, which `imap` and `smtp` perform when `needs_starttls` says so.
//! Any other security setting is refused before connecting, so a password
//! never crosses the network in plain text. Certificates are checked against
//! the system trust bundle (`SSL_CERT_FILE`, then the Debian/Arch, Fedora and
//! openSUSE locations) with rustls on the AWS-LC provider already used by the
//! HTTP clients; the server name must match the configured host. Windows has no
//! such bundle: it judges the certificates itself, as it does for the HTTP clients.
//!
//! `upgrade` refuses when the server sent anything after its STARTTLS reply
//! and before the handshake, which would otherwise let an attacker inject
//! plain-text responses into the encrypted session.
//!
//! For the protocol tests, `HAPPY_BOT_MAIL_PLAINTEXT_LOOPBACK=1` lets the
//! daemon talk plain text to a server on this computer only (127.0.0.1,
//! ::1 or localhost), skipping the TLS step. Nothing else changes.
//!
//! `Wire` reads CRLF lines bounded to `MAX_LINE` and exact byte counts for
//! IMAP literals; every read, write and handshake has `TIMEOUT`.
use super::super::api::{Fault, Result};
use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::TcpStream,
    time::timeout,
};
#[cfg(any(target_os = "linux", test))]
use tokio_rustls::rustls::{
    RootCertStore,
    pki_types::{CertificateDer, pem::PemObject},
};
use tokio_rustls::{
    TlsConnector,
    rustls::{ClientConfig, ConfigBuilder, WantsVerifier, pki_types::ServerName},
};

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_LINE: usize = 1024 * 1024;
#[cfg(target_os = "linux")]
const BUNDLES: [&str; 4] = [
    "/etc/ssl/certs/ca-certificates.crt",
    "/etc/pki/tls/certs/ca-bundle.crt",
    "/etc/ssl/ca-bundle.pem",
    "/etc/ssl/cert.pem",
];

/// A plain or encrypted connection, read and written the same way.
trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

/// The system's trusted roots, read once.
#[cfg(target_os = "linux")]
fn roots() -> RootCertStore {
    let mut store = RootCertStore::empty();
    let file = std::env::var_os("SSL_CERT_FILE")
        .map(std::path::PathBuf::from)
        .into_iter()
        .chain(BUNDLES.iter().map(std::path::PathBuf::from))
        .find(|p| p.is_file());
    if let Some(path) = file
        && let Ok(bytes) = std::fs::read(path)
    {
        for cert in CertificateDer::pem_slice_iter(&bytes).flatten() {
            let _ = store.add(cert);
        }
    }
    store
}
fn builder() -> ConfigBuilder<ClientConfig, WantsVerifier> {
    ClientConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("AWS-LC supports the default TLS versions")
}
#[cfg(any(target_os = "linux", test))]
fn config(roots: RootCertStore) -> Arc<ClientConfig> {
    Arc::new(
        builder()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    )
}
#[cfg(target_os = "linux")]
static SYSTEM: LazyLock<Arc<ClientConfig>> = LazyLock::new(|| config(roots()));
#[cfg(windows)]
static SYSTEM: LazyLock<Arc<ClientConfig>> = LazyLock::new(|| {
    use rustls_platform_verifier::BuilderVerifierExt;
    let judged = builder()
        .with_platform_verifier()
        .expect("Windows can judge certificates");
    Arc::new(judged.with_no_client_auth())
});

fn plaintext_allowed(host: &str) -> bool {
    std::env::var("HAPPY_BOT_MAIL_PLAINTEXT_LOOPBACK").as_deref() == Ok("1")
        && (host == "localhost"
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback()))
}
pub(super) struct Wire {
    stream: BufReader<Box<dyn Io>>,
    pub host: String,
    pending_starttls: bool,
    tls: Arc<ClientConfig>,
}
fn silent(host: &str) -> Fault {
    Fault::new(
        "unavailable",
        format!("The mail server {host} did not answer securely."),
    )
}
async fn handshake(
    stream: Box<dyn Io>,
    host: &str,
    tls: &Arc<ClientConfig>,
) -> Result<Box<dyn Io>> {
    let name = ServerName::try_from(host.to_owned())
        .map_err(|_| Fault::invalid("Check the mail server name."))?;
    let secured = timeout(
        TIMEOUT,
        TlsConnector::from(tls.clone()).connect(name, stream),
    )
    .await
    .map_err(|_| silent(host))?
    .map_err(|_| {
        Fault::new(
            "unavailable",
            format!(
                "The mail server {host} did not prove its identity, so Happy Bot did not sign in."
            ),
        )
    })?;
    Ok(Box::new(secured))
}
impl Wire {
    /// Connect for `security` ("ssl" or "starttls"); see the module header.
    pub async fn connect(host: &str, port: i64, security: &str) -> Result<Self> {
        Self::connect_with(host, port, security, SYSTEM.clone()).await
    }
    async fn connect_with(
        host: &str,
        port: i64,
        security: &str,
        tls: Arc<ClientConfig>,
    ) -> Result<Self> {
        let plain = plaintext_allowed(host);
        if !plain && !matches!(security, "ssl" | "starttls") {
            return Err(Fault::invalid(
                "Choose SSL/TLS or STARTTLS for the mail server.",
            ));
        }
        let port =
            u16::try_from(port).map_err(|_| Fault::invalid("Check the mail server port."))?;
        let tcp = timeout(TIMEOUT, TcpStream::connect((host, port)))
            .await
            .map_err(|_| silent(host))?
            .map_err(|_| silent(host))?;
        let mut stream: Box<dyn Io> = Box::new(tcp);
        if !plain && security == "ssl" {
            stream = handshake(stream, host, &tls).await?;
        }
        Ok(Self {
            stream: BufReader::new(stream),
            host: host.into(),
            pending_starttls: !plain && security == "starttls",
            tls,
        })
    }
    /// Whether the protocol must send STARTTLS and call `upgrade` before
    /// anything else, in particular before signing in.
    pub fn needs_starttls(&self) -> bool {
        self.pending_starttls
    }
    /// Encrypt the connection after the server accepted STARTTLS.
    pub async fn upgrade(&mut self) -> Result<()> {
        if !self.stream.buffer().is_empty() {
            return Err(Fault::new(
                "unavailable",
                format!(
                    "The mail server {} sent data before encryption started, so Happy Bot did not sign in.",
                    self.host
                ),
            ));
        }
        let placeholder: Box<dyn Io> =
            Box::new(tokio::io::join(tokio::io::empty(), tokio::io::sink()));
        let plain = std::mem::replace(&mut self.stream, BufReader::new(placeholder)).into_inner();
        let secured = handshake(plain, &self.host, &self.tls).await?;
        self.stream = BufReader::new(secured);
        self.pending_starttls = false;
        Ok(())
    }
    pub async fn line(&mut self) -> Result<String> {
        let mut buf = Vec::new();
        let read = timeout(
            TIMEOUT,
            (&mut self.stream)
                .take(MAX_LINE as u64)
                .read_until(b'\n', &mut buf),
        )
        .await
        .map_err(|_| silent(&self.host))?
        .map_err(|_| silent(&self.host))?;
        if read == 0 || !buf.ends_with(b"\n") {
            return Err(Fault::new(
                "unavailable",
                "The mail server closed the connection.",
            ));
        }
        while buf.last().is_some_and(|b| matches!(b, b'\r' | b'\n')) {
            buf.pop();
        }
        Ok(String::from_utf8_lossy(&buf).into_owned())
    }
    pub async fn exact(&mut self, count: usize) -> Result<Vec<u8>> {
        if count > 64 * 1024 * 1024 {
            return Err(Fault::failed("The message is too large to read."));
        }
        let mut buf = vec![0; count];
        timeout(TIMEOUT, self.stream.read_exact(&mut buf))
            .await
            .map_err(|_| silent(&self.host))?
            .map_err(|_| silent(&self.host))?;
        Ok(buf)
    }
    pub async fn send(&mut self, bytes: &[u8]) -> Result<()> {
        let host = self.host.clone();
        let stream = self.stream.get_mut();
        timeout(TIMEOUT, async {
            stream.write_all(bytes).await?;
            stream.flush().await
        })
        .await
        .map_err(|_| silent(&host))?
        .map_err(|_| silent(&host))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;
    use tokio_rustls::{
        TlsAcceptor,
        rustls::{ServerConfig, pki_types::PrivateKeyDer},
    };

    // A self-signed certificate for "localhost", test data only (tests/fixtures).
    const CERT: &str = include_str!("../../../tests/fixtures/mail-tls/localhost.crt");
    const KEY: &str = include_str!("../../../tests/fixtures/mail-tls/localhost.key");

    fn server() -> TlsAcceptor {
        let certs: Vec<_> = CertificateDer::pem_slice_iter(CERT.as_bytes())
            .flatten()
            .collect();
        let key = PrivateKeyDer::from_pem_slice(KEY.as_bytes()).unwrap();
        let config = ServerConfig::builder_with_provider(Arc::new(
            tokio_rustls::rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .unwrap();
        TlsAcceptor::from(Arc::new(config))
    }
    fn trusting() -> Arc<ClientConfig> {
        let mut store = RootCertStore::empty();
        for cert in CertificateDer::pem_slice_iter(CERT.as_bytes()).flatten() {
            store.add(cert).unwrap();
        }
        config(store)
    }

    #[tokio::test]
    async fn implicit_tls_and_starttls_reach_a_trusted_server() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port().into();
        let acceptor = server();
        tokio::spawn(async move {
            // First connection: implicit TLS.
            let (tcp, _) = listener.accept().await.unwrap();
            let mut tls = acceptor.accept(tcp).await.unwrap();
            tls.write_all(b"* OK secure\r\n").await.unwrap();
            tls.flush().await.unwrap();
            // Second: plain greeting, then STARTTLS.
            let (mut tcp, _) = listener.accept().await.unwrap();
            tcp.write_all(b"220 ready\r\n").await.unwrap();
            let mut tls = acceptor.accept(tcp).await.unwrap();
            tls.write_all(b"250 encrypted\r\n").await.unwrap();
            tls.flush().await.unwrap();
        });
        let mut ssl = Wire::connect_with("localhost", port, "ssl", trusting())
            .await
            .unwrap();
        assert!(!ssl.needs_starttls());
        assert_eq!(ssl.line().await.unwrap(), "* OK secure");
        let mut start = Wire::connect_with("localhost", port, "starttls", trusting())
            .await
            .unwrap();
        assert!(start.needs_starttls());
        assert_eq!(start.line().await.unwrap(), "220 ready");
        start.upgrade().await.unwrap();
        assert!(!start.needs_starttls());
        assert_eq!(start.line().await.unwrap(), "250 encrypted");
    }

    #[tokio::test]
    async fn untrusted_certificates_and_plain_text_are_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port().into();
        let acceptor = server();
        tokio::spawn(async move {
            for _ in 0..2 {
                let (tcp, _) = listener.accept().await.unwrap();
                let _ = acceptor.accept(tcp).await;
            }
        });
        for tls in [config(RootCertStore::empty()), SYSTEM.clone()] {
            let refused = Wire::connect_with("localhost", port, "ssl", tls).await;
            let why = refused.err().unwrap().message;
            assert!(why.contains("did not prove its identity"), "{why}");
        }
        let plain = Wire::connect_with("localhost", port, "none", trusting()).await;
        assert_eq!(plain.err().unwrap().code, "invalid");
    }

    /// Needs the internet, so it runs only when asked for. Nobody signs in.
    #[tokio::test]
    #[ignore = "needs the internet"]
    async fn a_public_mail_server_is_trusted() {
        let mut wire = Wire::connect("imap.gmail.com", 993, "ssl").await.unwrap();
        assert!(wire.line().await.unwrap().starts_with("* OK"));
    }

    #[tokio::test]
    async fn data_before_the_handshake_is_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port().into();
        tokio::spawn(async move {
            let (mut tcp, _) = listener.accept().await.unwrap();
            // A STARTTLS reply with an injected extra line in the same packet.
            tcp.write_all(b"220 go ahead\r\n250 injected\r\n")
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_secs(2)).await;
        });
        let mut wire = Wire::connect_with("localhost", port, "starttls", trusting())
            .await
            .unwrap();
        assert_eq!(wire.line().await.unwrap(), "220 go ahead");
        let refused = wire.upgrade().await.err().unwrap();
        assert!(refused.message.contains("before encryption started"));
    }
}
