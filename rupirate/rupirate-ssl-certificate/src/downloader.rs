//! The configurable certificate downloader and the `SslCertificate`
//! facade.

use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use x509_parser::pem::Pem;

use crate::certificate::Certificate;
use crate::host::{is_non_public, parse_host_port};
use crate::Error;

/// A verifier that accepts any certificate. Used only when a
/// [`Downloader`] is built with `verify(false)`. This is insecure by
/// design: it exists so callers can inspect expired or self-signed
/// certificates. Never use it to decide whether a connection is trustworthy.
#[derive(Debug)]
struct AcceptAllVerifier {
    schemes: Vec<rustls::SignatureScheme>,
}

impl rustls::client::danger::ServerCertVerifier for AcceptAllVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.schemes.clone()
    }
}

/// Configurable certificate downloader. Build one with
/// [`SslCertificate::download`] or [`Downloader::new`], tune it, then
/// fetch with `for_host`, `for_url`, or `chain_for_host`.
#[derive(Debug, Clone)]
pub struct Downloader {
    timeout: Duration,
    verify: bool,
    ca_pem: Option<Vec<u8>>,
    additional_ca_pem: Vec<Vec<u8>>,
    alpn_protocols: Vec<Vec<u8>>,
    allow_private_addresses: bool,
    server_name: Option<String>,
}

/// A presented certificate chain, leaf first, as a concept type instead
/// of a bare vector.
#[derive(Debug, Clone, Default)]
#[must_use]
pub struct CertificateChain {
    certificates: Vec<Certificate>,
}

impl CertificateChain {
    /// Wrap certificates (leaf first) as a chain.
    pub fn new(certificates: Vec<Certificate>) -> Self {
        Self { certificates }
    }
    /// The leaf (end-entity) certificate.
    pub fn leaf(&self) -> Option<&Certificate> {
        self.certificates.first()
    }
    /// Everything after the leaf, in presented order.
    pub fn intermediates(&self) -> &[Certificate] {
        self.certificates.get(1..).unwrap_or(&[])
    }
    /// The last presented certificate, often a root or intermediate.
    pub fn last(&self) -> Option<&Certificate> {
        self.certificates.last()
    }
    /// Number of certificates presented.
    pub fn len(&self) -> usize {
        self.certificates.len()
    }
    /// Whether no certificates were presented.
    pub fn is_empty(&self) -> bool {
        self.certificates.is_empty()
    }
    /// All certificates, leaf first.
    pub fn certificates(&self) -> &[Certificate] {
        &self.certificates
    }
    /// Consume into the plain vector.
    pub fn into_vec(self) -> Vec<Certificate> {
        self.certificates
    }
    /// The whole chain as concatenated PEM, leaf first.
    pub fn to_pem(&self) -> String {
        self.certificates.iter().map(Certificate::to_pem).collect()
    }
}
impl IntoIterator for CertificateChain {
    type Item = Certificate;
    type IntoIter = std::vec::IntoIter<Certificate>;
    fn into_iter(self) -> Self::IntoIter {
        self.certificates.into_iter()
    }
}

/// One fetch: the presented chain plus what was negotiated.
#[derive(Debug, Clone)]
#[must_use]
pub struct FetchReport {
    /// The presented chain, leaf first.
    pub chain: CertificateChain,
    /// Negotiated TLS version, e.g. `"TLSv1.3"`, when known.
    pub tls_version: Option<String>,
    /// Negotiated cipher suite name, when known.
    pub cipher_suite: Option<String>,
    /// Negotiated ALPN protocol, when the server selected one.
    pub alpn_protocol: Option<String>,
    /// The address that was connected to.
    pub peer_address: Option<std::net::SocketAddr>,
}

impl Default for Downloader {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(10),
            verify: true,
            ca_pem: None,
            additional_ca_pem: Vec::new(),
            alpn_protocols: Vec::new(),
            allow_private_addresses: false,
            server_name: None,
        }
    }
}

impl Downloader {
    /// A downloader with the defaults: 10 s timeout, verification on,
    /// the Mozilla roots shipped in `webpki-roots`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Overall budget for one fetch: DNS resolution, connecting, and
    /// the TLS handshake together. A fetch that exceeds it returns
    /// [`Error::Timeout`]. Values under 1 ms are clamped to 1 ms,
    /// because a zero timeout cannot connect.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        // Clamp both ends: Instant + Duration::MAX panics in the worker.
        self.timeout = timeout.clamp(Duration::from_millis(1), Duration::from_secs(600));
        self
    }

    /// When `false`, the TLS handshake accepts any certificate,
    /// including expired and self-signed ones, so the certificate can
    /// still be inspected. The default is `true`. Turning verification
    /// off does not make the connection trustworthy; it only lets you
    /// read the certificate the server sent.
    pub fn verify(mut self, verify: bool) -> Self {
        self.verify = verify;
        self
    }

    /// Trust these PEM-encoded CA certificates instead of the Mozilla
    /// roots. Useful for private CAs and internal hosts. Returns an
    /// error at fetch time when the bundle holds no certificates.
    /// Has no effect when verification is off (`verify(false)`).
    pub fn with_ca_pem(mut self, pem: &[u8]) -> Self {
        self.ca_pem = Some(pem.to_vec());
        self
    }

    /// Trust these PEM CA certificates *in addition to* the Mozilla
    /// roots (unlike [`Downloader::with_ca_pem`], which replaces them).
    pub fn add_ca_pem(mut self, pem: &[u8]) -> Self {
        self.additional_ca_pem.push(pem.to_vec());
        self
    }

    /// Offer these ALPN protocol names (for example `b"h2"` and
    /// `b"http/1.1"`) in the handshake, so
    /// [`FetchReport::alpn_protocol`] can report what the server
    /// selected. Nothing is offered by default.
    pub fn with_alpn_protocols(mut self, protocols: &[&[u8]]) -> Self {
        self.alpn_protocols = protocols.iter().map(|p| p.to_vec()).collect();
        self
    }

    /// Trust the PEM CA bundle in a file instead of the Mozilla roots.
    /// The file is read at fetch time, bounded by
    /// [`crate::MAX_CERTIFICATE_BYTES`].
    ///
    /// # Errors
    /// Returns an error when the file cannot be read or is too large.
    pub fn with_ca_file(self, path: &Path) -> Result<Self, Error> {
        use std::io::Read as _;
        let file = std::fs::File::open(path).map_err(|e| Error::CannotReadFile {
            path: path.to_string_lossy().into_owned(),
            source: e,
        })?;
        let mut bytes = Vec::new();
        file.take((crate::MAX_CERTIFICATE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() > crate::MAX_CERTIFICATE_BYTES {
            return Err(Error::TooLarge {
                limit: crate::MAX_CERTIFICATE_BYTES,
            });
        }
        Ok(self.with_ca_pem(&bytes))
    }

    /// Accept any certificate, including expired and self-signed ones,
    /// so it can be inspected. Explicit spelling of `verify(false)`:
    /// the connection is not trustworthy, only readable.
    pub fn dangerously_accept_any_certificate(mut self) -> Self {
        self.verify = false;
        self
    }

    /// Permit connecting to private, loopback, link-local, and other
    /// non-public addresses. Off by default as an SSRF guard: a
    /// caller-supplied host that resolves to `127.0.0.1`,
    /// `169.254.169.254`, or a LAN address is refused with
    /// [`Error::BlockedAddress`]. Turn this on only to check internal
    /// hosts you chose yourself. The check runs on the resolved
    /// addresses that are then connected to, so DNS rebinding between
    /// check and connect does not apply.
    pub fn allow_private_addresses(mut self, allow: bool) -> Self {
        self.allow_private_addresses = allow;
        self
    }

    /// Send this name as SNI and verify against it, instead of the host
    /// being connected to. Use it to check the certificate a server
    /// presents for a name while connecting to its IP address.
    pub fn server_name(mut self, name: impl Into<String>) -> Self {
        self.server_name = Some(name.into());
        self
    }

    fn provider() -> Arc<rustls::crypto::CryptoProvider> {
        // Pin the crypto provider explicitly: the workspace may compile
        // rustls with both aws-lc-rs and ring (feature unification across
        // crates), in which case CryptoProvider::get_default() panics
        // because it cannot pick one. Using builder_with_provider avoids
        // the process-global default entirely.
        Arc::new(rustls::crypto::aws_lc_rs::default_provider())
    }

    fn build_config(&self) -> Result<rustls::ClientConfig, Error> {
        let provider = Self::provider();
        let builder = rustls::ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
            .expect("TLS 1.2/1.3 are always available");
        if self.verify {
            let bundle_bytes: usize = self.ca_pem.as_ref().map_or(0, Vec::len)
                + self.additional_ca_pem.iter().map(Vec::len).sum::<usize>();
            if bundle_bytes > crate::MAX_CERTIFICATE_BYTES {
                return Err(Error::TooLarge {
                    limit: crate::MAX_CERTIFICATE_BYTES,
                });
            }
            let mut roots = rustls::RootCertStore::empty();
            match &self.ca_pem {
                Some(pem) => {
                    let mut found = 0;
                    for block in Pem::iter_from_buffer(pem.as_slice()) {
                        let block = block.map_err(|e| Error::InvalidPem(e.to_string()))?;
                        if block.label == "CERTIFICATE" || block.label == "TRUSTED CERTIFICATE" {
                            roots
                                .add(rustls::pki_types::CertificateDer::from(block.contents))
                                .map_err(|e| Error::InvalidCertificate(e.to_string()))?;
                            found += 1;
                        }
                    }
                    if found == 0 {
                        return Err(Error::InvalidPem(
                            "no certificates found in CA bundle".to_string(),
                        ));
                    }
                }
                None => {
                    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
                }
            }
            for pem in &self.additional_ca_pem {
                let mut found = 0;
                for block in Pem::iter_from_buffer(pem.as_slice()) {
                    let block = block.map_err(|e| Error::InvalidPem(e.to_string()))?;
                    if block.label == "CERTIFICATE" || block.label == "TRUSTED CERTIFICATE" {
                        roots
                            .add(rustls::pki_types::CertificateDer::from(block.contents))
                            .map_err(|e| Error::InvalidCertificate(e.to_string()))?;
                        found += 1;
                    }
                }
                if found == 0 {
                    return Err(Error::InvalidPem(
                        "no certificates found in additional CA bundle".to_string(),
                    ));
                }
            }
            let mut config = builder.with_root_certificates(roots).with_no_client_auth();
            config.alpn_protocols = self.alpn_protocols.clone();
            Ok(config)
        } else {
            let verifier = AcceptAllVerifier {
                schemes: provider
                    .signature_verification_algorithms
                    .supported_schemes(),
            };
            let mut config = builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(verifier))
                .with_no_client_auth();
            config.alpn_protocols = self.alpn_protocols.clone();
            Ok(config)
        }
    }

    fn connect(
        &self,
        host: &str,
        port: u16,
    ) -> Result<
        (
            rustls::StreamOwned<rustls::ClientConnection, TcpStream>,
            std::net::SocketAddr,
        ),
        Error,
    > {
        if port == 0 {
            return Err(Error::InvalidUrl(
                format!("{host}:{port}"),
                "port must not be 0".to_string(),
            ));
        }
        let host = host.trim().trim_end_matches('.');
        if host.is_empty()
            || host
                .chars()
                .any(|c| c.is_control() || c == ' ' || c == '\\')
        {
            return Err(Error::InvalidHost(
                host.to_string(),
                "host is empty or contains whitespace/control characters".to_string(),
            ));
        }
        let config = self.build_config()?;
        let sni = self.server_name.as_deref().unwrap_or(host);
        let server_name = rustls::pki_types::ServerName::try_from(sni.to_string())
            .map_err(|e| Error::InvalidHost(sni.to_string(), e.to_string()))?;
        let mut conn = rustls::ClientConnection::new(Arc::new(config), server_name)
            .map_err(|e| Error::HandshakeFailed(host.to_string(), e.to_string()))?;
        let addrs: Vec<std::net::SocketAddr> = (host, port)
            .to_socket_addrs()
            .map_err(|e| Error::ConnectionFailed {
                host: host.to_string(),
                port,
                source: e,
            })?
            .collect();
        if !self.allow_private_addresses {
            // Judge every resolved address: a name answering with one
            // public and one private address is a rebinding attempt,
            // not a choice to pick from.
            if let Some(addr) = addrs.iter().find(|a| is_non_public(a.ip())) {
                return Err(Error::BlockedAddress {
                    host: host.to_string(),
                    addr: addr.ip(),
                });
            }
        }
        if addrs.is_empty() {
            return Err(Error::ConnectionFailed {
                host: host.to_string(),
                port,
                source: std::io::Error::new(std::io::ErrorKind::NotFound, "host did not resolve"),
            });
        }
        // Bound the worker as well as the caller: a name resolving to
        // many dead addresses must not keep connecting at the full
        // timeout each after the caller has already timed out. Try at
        // most 16 addresses inside one overall connect budget.
        let deadline = Instant::now() + self.timeout;
        let mut last_err: Option<std::io::Error> = None;
        let mut sock = None;
        let mut peer = None;
        for addr in addrs.into_iter().take(16) {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match TcpStream::connect_timeout(&addr, remaining) {
                Ok(s) => {
                    sock = Some(s);
                    peer = Some(addr);
                    break;
                }
                Err(e) => last_err = Some(e),
            }
        }
        let peer =
            peer.unwrap_or_else(|| std::net::SocketAddr::new(IpAddr::from([0, 0, 0, 0]), port));
        let mut sock = sock.ok_or_else(|| Error::ConnectionFailed {
            host: host.to_string(),
            port,
            source: last_err.unwrap_or_else(|| std::io::Error::other("connect failed")),
        })?;
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(1));
        sock.set_read_timeout(Some(remaining)).ok();
        sock.set_write_timeout(Some(remaining)).ok();
        // Complete the handshake; the TLS alert on failure is surfaced
        // as an I/O error, which we translate.
        conn.complete_io(&mut sock)
            .map_err(|e| Error::HandshakeFailed(host.to_string(), e.to_string()))?;
        Ok((rustls::StreamOwned::new(conn, sock), peer))
    }

    fn fetch_report_inner(&self, host: &str, port: u16) -> Result<FetchReport, Error> {
        let (mut stream, peer) = self.connect(host, port)?;
        let tls_version = stream.conn.protocol_version().map(|v| format!("{v:?}"));
        let cipher_suite = stream
            .conn
            .negotiated_cipher_suite()
            .map(|suite| format!("{:?}", suite.suite()));
        let alpn_protocol = stream
            .conn
            .alpn_protocol()
            .map(|p| String::from_utf8_lossy(p).into_owned());
        let certs = stream
            .conn
            .peer_certificates()
            .ok_or(Error::NoCertificates)?;
        if certs.is_empty() {
            return Err(Error::NoCertificates);
        }
        let mut out = Vec::with_capacity(certs.len());
        for cert in certs {
            out.push(Certificate::from_der(cert.as_ref())?);
        }
        stream.conn.send_close_notify();
        Ok(FetchReport {
            chain: CertificateChain::new(out),
            tls_version,
            cipher_suite,
            alpn_protocol,
            peer_address: Some(peer),
        })
    }

    /// Fetch with the overall timeout enforced across DNS, connect, and
    /// handshake. The work runs on a worker thread so a resolver or a
    /// slow-drip handshake cannot hold the caller past the budget; on
    /// timeout the worker is detached and its socket timeouts end it.
    fn fetch_report(&self, host: &str, port: u16) -> Result<FetchReport, Error> {
        let downloader = self.clone();
        let host_owned = host.to_string();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(downloader.fetch_report_inner(&host_owned, port));
        });
        match rx.recv_timeout(self.timeout) {
            Ok(result) => result,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(Error::Timeout {
                host: host.to_string(),
                port,
            }),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(Error::HandshakeFailed(
                host.to_string(),
                "fetch worker stopped".to_string(),
            )),
        }
    }

    fn fetch_chain(&self, host: &str, port: u16) -> Result<Vec<Certificate>, Error> {
        Ok(self.fetch_report(host, port)?.chain.into_vec())
    }

    /// Fetch the chain for `host` (port 443) as a [`CertificateChain`].
    pub fn chain(&self, host: &str) -> Result<CertificateChain, Error> {
        Ok(self.fetch_report(host, 443)?.chain)
    }

    /// Fetch the chain and negotiated TLS details for `host` (port 443).
    pub fn report(&self, host: &str) -> Result<FetchReport, Error> {
        self.fetch_report(host, 443)
    }

    /// Fetch the chain and negotiated TLS details for `host` on `port`.
    pub fn report_for_host_port(&self, host: &str, port: u16) -> Result<FetchReport, Error> {
        self.fetch_report(host, port)
    }

    /// Fetch and parse the leaf certificate for `host` (port 443).
    pub fn for_host(&self, host: &str) -> Result<Certificate, Error> {
        self.for_host_port(host, 443)
    }

    /// Fetch and parse the leaf certificate for `host` on `port`.
    pub fn for_host_port(&self, host: &str, port: u16) -> Result<Certificate, Error> {
        self.chain_for_host_port(host, port)?
            .into_iter()
            .next()
            .ok_or(Error::NoCertificates)
    }

    /// Fetch and parse the leaf certificate for the host in `url`
    /// (default port 443, or the port in the URL).
    pub fn for_url(&self, url: &str) -> Result<Certificate, Error> {
        let (host, port) = parse_host_port(url)?;
        self.for_host_port(&host, port)
    }

    /// Fetch the full certificate chain presented by `host` (port 443),
    /// leaf first, in the order the server sent it.
    pub fn chain_for_host(&self, host: &str) -> Result<Vec<Certificate>, Error> {
        self.chain_for_host_port(host, 443)
    }

    /// Fetch the full certificate chain presented by `host` on `port`,
    /// leaf first, in the order the server sent it.
    pub fn chain_for_host_port(&self, host: &str, port: u16) -> Result<Vec<Certificate>, Error> {
        self.fetch_chain(host, port)
    }
}

/// Fetch the leaf certificate presented by `host` on port 443.
pub struct SslCertificate;

impl SslCertificate {
    /// Start a configurable download (timeout, verification, custom CA).
    pub fn download() -> Downloader {
        Downloader::new()
    }

    /// Fetch and parse the certificate for `host` (port 443), verifying
    /// the chain and host name against the Mozilla roots.
    pub fn for_host(host: &str) -> Result<Certificate, Error> {
        Downloader::new().for_host(host)
    }

    /// Fetch and parse the certificate for `host` on `port`.
    pub fn for_host_port(host: &str, port: u16) -> Result<Certificate, Error> {
        Downloader::new().for_host_port(host, port)
    }

    /// Fetch and parse the certificate for the host in `url`
    /// (default port 443, or the port in the URL).
    pub fn for_url(url: &str) -> Result<Certificate, Error> {
        Downloader::new().for_url(url)
    }

    /// Fetch the full certificate chain presented by `host` (port 443),
    /// leaf first.
    pub fn download_chain(host: &str) -> Result<Vec<Certificate>, Error> {
        Downloader::new().chain_for_host(host)
    }

    /// Fetch the full certificate chain presented by `host` on `port`,
    /// leaf first.
    pub fn download_chain_port(host: &str, port: u16) -> Result<Vec<Certificate>, Error> {
        Downloader::new().chain_for_host_port(host, port)
    }
}
