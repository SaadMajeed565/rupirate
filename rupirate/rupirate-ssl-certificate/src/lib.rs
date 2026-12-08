//! Fetch and validate SSL certificates for a host.
//!
//! The entry point is [`SslCertificate`]: [`SslCertificate::for_host`]
//! opens a TLS connection to a host's port 443, grabs the presented
//! certificate chain, and parses the leaf certificate. [`Downloader`]
//! is the configurable builder behind it (timeout, verification on/off,
//! custom CA bundle, chain download, URL input).
//!
//! Certificates can also be loaded without any network access:
//! [`Certificate::from_der`], [`Certificate::from_pem`] and
//! [`Certificate::from_file`].
//!
//! ```rust,no_run
//! use rupirate_ssl_certificate::SslCertificate;
//!
//! let cert = SslCertificate::for_host("example.com").unwrap();
//! assert!(cert.is_valid());
//! println!("expires in {} days", cert.days_until_expiry());
//! ```

use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;
use x509_parser::objects::{oid2sn, oid_registry};
use x509_parser::pem::Pem;
use x509_parser::prelude::*;

/// Errors that can occur while fetching or parsing a certificate.
#[derive(Debug, Error)]
pub enum SslCertificateError {
    /// The host name is not a valid DNS name or IP address for TLS (SNI).
    #[error("invalid host name {0:?}: {1}")]
    InvalidHost(String, String),
    /// The URL could not be parsed into a host and port.
    #[error("invalid URL {0:?}: {1}")]
    InvalidUrl(String, String),
    /// The TCP connection could not be established.
    #[error("could not connect to {host}:{port}: {source}")]
    ConnectionFailed {
        /// The host.
        host: String,
        /// The port.
        port: u16,
        /// The underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The TLS handshake failed.
    #[error("TLS handshake with {0} failed: {1}")]
    HandshakeFailed(String, String),
    /// The server presented no certificates.
    #[error("server presented no certificates")]
    NoCertificates,
    /// A certificate's DER could not be parsed.
    #[error("could not parse certificate: {0}")]
    InvalidCertificate(String),
    /// PEM data could not be parsed.
    #[error("could not parse PEM data: {0}")]
    InvalidPem(String),
    /// A certificate file could not be read.
    #[error("could not read certificate file {path:?}: {source}")]
    CannotReadFile {
        /// The file path.
        path: String,
        /// The underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// A plain I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// OIDs of signature algorithms that use SHA-1.
const SHA1_SIGNATURE_OIDS: [&str; 3] = [
    "1.2.840.113549.1.1.5", // sha1WithRSAEncryption
    "1.2.840.10045.4.1",    // ecdsa-with-SHA1
    "1.2.840.10040.4.3",    // dsa-with-sha1
];

/// OID of the Certificate Transparency pre-certificate poison extension.
const CT_POISON_OID: &str = "1.3.6.1.4.1.11129.2.4.3";

/// A parsed X.509 certificate (the leaf of a TLS handshake, or any DER
/// certificate via [`Certificate::from_der`]).
#[derive(Debug, Clone)]
pub struct Certificate {
    /// DER-encoded certificate bytes.
    der: Vec<u8>,
    /// Subject distinguished name, e.g. `CN=example.com`.
    pub subject: String,
    /// Issuer distinguished name.
    pub issuer: String,
    /// Not-before time (Unix timestamp).
    pub not_before: i64,
    /// Not-after time (Unix timestamp).
    pub not_after: i64,
    /// DNS names from the Subject Alternative Name extension.
    pub dns_names: Vec<String>,
    /// IP addresses from the Subject Alternative Name extension.
    pub ip_addresses: Vec<String>,
    /// Common name, if present.
    pub common_name: Option<String>,
    /// Issuer common name, if present.
    pub issuer_common_name: Option<String>,
    /// Issuer organization, if present.
    pub organization: Option<String>,
    /// Subject organization, if present.
    pub subject_organization: Option<String>,
    /// Decimal serial number.
    pub serial_number: String,
    /// Signature algorithm name (e.g. `sha256WithRSAEncryption`), or the
    /// dotted OID when the algorithm is unknown.
    pub signature_algorithm: String,
    /// Public key algorithm name (e.g. `rsaEncryption`), or `Unknown`.
    pub public_key_algorithm: String,
    /// Public key size in bits, when it could be determined.
    pub public_key_size: Option<usize>,
    /// Lowercase, unseparated SHA-1 fingerprint of the DER bytes.
    pub sha1_fingerprint: String,
    /// Lowercase, unseparated SHA-256 fingerprint of the DER bytes.
    pub sha256_fingerprint: String,
    /// `true` when the certificate carries the CT pre-certificate poison
    /// extension.
    pub is_pre_certificate: bool,
    /// `true` when the basic constraints mark this certificate as a CA.
    pub is_ca: bool,
    /// Dotted OID of the signature algorithm, kept so [`Certificate::uses_sha1`]
    /// does not have to map the algorithm name back to an OID.
    signature_algorithm_oid: String,
}

impl Certificate {
    /// Parse a certificate from DER bytes. Trailing data after the
    /// certificate is rejected.
    pub fn from_der(der: &[u8]) -> Result<Self, SslCertificateError> {
        let (rest, cert) = X509Certificate::from_der(der)
            .map_err(|e| SslCertificateError::InvalidCertificate(e.to_string()))?;
        if !rest.is_empty() {
            return Err(SslCertificateError::InvalidCertificate(
                "trailing data after certificate".to_string(),
            ));
        }
        Self::from_parsed(&cert, der)
    }

    /// Parse the first certificate in PEM data. Leading text and other
    /// PEM blocks (for example a private key) are skipped.
    pub fn from_pem(pem: &[u8]) -> Result<Self, SslCertificateError> {
        Self::all_from_pem(pem)?.into_iter().next().ok_or_else(|| {
            SslCertificateError::InvalidCertificate("no certificate found in PEM data".to_string())
        })
    }

    /// Parse the first certificate in a PEM string.
    pub fn from_pem_str(pem: &str) -> Result<Self, SslCertificateError> {
        Self::from_pem(pem.as_bytes())
    }

    /// Parse every certificate in PEM data, in order.
    pub fn all_from_pem(pem: &[u8]) -> Result<Vec<Self>, SslCertificateError> {
        let mut certs = Vec::new();
        for block in Pem::iter_from_buffer(pem) {
            let block = block.map_err(|e| SslCertificateError::InvalidPem(e.to_string()))?;
            if block.label == "CERTIFICATE" {
                certs.push(Self::from_der(&block.contents)?);
            }
        }
        Ok(certs)
    }

    /// Load a certificate from a file. PEM files (starting with
    /// `-----BEGIN`) and raw DER files are both accepted; for PEM files
    /// the first certificate is used.
    pub fn from_file(path: &Path) -> Result<Self, SslCertificateError> {
        let bytes = std::fs::read(path).map_err(|e| SslCertificateError::CannotReadFile {
            path: path.to_string_lossy().into_owned(),
            source: e,
        })?;
        let trimmed = bytes
            .iter()
            .position(|b| !b.is_ascii_whitespace())
            .map(|i| &bytes[i..])
            .unwrap_or(&bytes[..]);
        if trimmed.starts_with(b"-----BEGIN") {
            Self::from_pem(&bytes)
        } else {
            Self::from_der(&bytes)
        }
    }

    fn from_parsed(cert: &X509Certificate<'_>, der: &[u8]) -> Result<Self, SslCertificateError> {
        let validity = cert.validity();
        let mut dns_names = Vec::new();
        let mut ip_addresses = Vec::new();
        if let Ok(Some(san)) = cert.subject_alternative_name() {
            for name in san.value.general_names.iter() {
                match name {
                    GeneralName::DNSName(dns) => dns_names.push(dns.to_string()),
                    GeneralName::IPAddress(bytes) => {
                        if bytes.len() == 4 {
                            ip_addresses.push(
                                IpAddr::from([bytes[0], bytes[1], bytes[2], bytes[3]]).to_string(),
                            );
                        } else if bytes.len() == 16 {
                            let mut octets = [0u8; 16];
                            octets.copy_from_slice(bytes);
                            ip_addresses.push(IpAddr::from(octets).to_string());
                        }
                    }
                    _ => {}
                }
            }
        }
        let common_name = cert
            .subject()
            .iter_common_name()
            .next()
            .and_then(|cn| cn.as_str().ok())
            .map(|s| s.to_string())
            .or_else(|| {
                cert.subject()
                    .iter_common_name()
                    .next()
                    .map(|cn| String::from_utf8_lossy(cn.as_slice()).into_owned())
            });
        let issuer_common_name = cert
            .issuer()
            .iter_common_name()
            .next()
            .and_then(|cn| cn.as_str().ok())
            .map(|s| s.to_string());
        let organization = cert
            .issuer()
            .iter_organization()
            .next()
            .and_then(|o| o.as_str().ok())
            .map(|s| s.to_string());
        let subject_organization = cert
            .subject()
            .iter_organization()
            .next()
            .and_then(|o| o.as_str().ok())
            .map(|s| s.to_string());
        let tbs = &cert.tbs_certificate;
        let signature_algorithm_oid = tbs.signature.algorithm.to_string();
        let signature_algorithm = oid2sn(&tbs.signature.algorithm, oid_registry())
            .map(|s| s.to_string())
            .unwrap_or_else(|_| signature_algorithm_oid.clone());
        let public_key_algorithm = oid2sn(&tbs.subject_pki.algorithm.algorithm, oid_registry())
            .map(|s| s.to_string())
            .unwrap_or_else(|_| "Unknown".to_string());
        let public_key_size = tbs
            .subject_pki
            .parsed()
            .map(|key| key.key_size())
            .ok()
            .filter(|size| *size > 0);
        let is_pre_certificate = cert
            .iter_extensions()
            .any(|ext| ext.oid.to_string() == CT_POISON_OID);
        let sha1_fingerprint = hex_digest::<sha1::Sha1>(der);
        let sha256_fingerprint = hex_digest::<sha2::Sha256>(der);
        Ok(Self {
            der: der.to_vec(),
            subject: cert.subject().to_string(),
            issuer: cert.issuer().to_string(),
            not_before: validity.not_before.timestamp(),
            not_after: validity.not_after.timestamp(),
            dns_names,
            ip_addresses,
            common_name,
            issuer_common_name,
            organization,
            subject_organization,
            serial_number: tbs.serial.to_string(),
            signature_algorithm,
            public_key_algorithm,
            public_key_size,
            sha1_fingerprint,
            sha256_fingerprint,
            is_pre_certificate,
            is_ca: cert.is_ca(),
            signature_algorithm_oid,
        })
    }

    /// The raw DER bytes of the certificate.
    pub fn der(&self) -> &[u8] {
        &self.der
    }

    /// The certificate in PEM format.
    pub fn to_pem(&self) -> String {
        use base64::Engine as _;
        let encoded = base64::engine::general_purpose::STANDARD.encode(&self.der);
        let mut out = String::from("-----BEGIN CERTIFICATE-----\n");
        for chunk in encoded.as_bytes().chunks(64) {
            out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
            out.push('\n');
        }
        out.push_str("-----END CERTIFICATE-----\n");
        out
    }

    /// The certificate's fields as a JSON object. The shape is
    /// Rust-native: timestamps are Unix seconds and the DER bytes are
    /// not included.
    pub fn to_json(&self) -> String {
        serde_json::json!({
            "subject": self.subject,
            "issuer": self.issuer,
            "common_name": self.common_name,
            "issuer_common_name": self.issuer_common_name,
            "organization": self.organization,
            "subject_organization": self.subject_organization,
            "serial_number": self.serial_number,
            "signature_algorithm": self.signature_algorithm,
            "public_key_algorithm": self.public_key_algorithm,
            "public_key_size": self.public_key_size,
            "not_before": self.not_before,
            "not_after": self.not_after,
            "dns_names": self.dns_names,
            "ip_addresses": self.ip_addresses,
            "domain": self.domain(),
            "additional_domains": self.additional_domains(),
            "sha1_fingerprint": self.sha1_fingerprint,
            "sha256_fingerprint": self.sha256_fingerprint,
            "is_valid": self.is_valid(),
            "is_expired": self.is_expired(),
            "is_self_signed": self.is_self_signed(),
            "uses_sha1": self.uses_sha1(),
            "is_ca": self.is_ca,
            "is_pre_certificate": self.is_pre_certificate,
            "days_until_expiry": self.days_until_expiry(),
            "lifespan_in_days": self.lifespan_in_days(),
        })
        .to_string()
    }

    /// Current Unix timestamp.
    fn now() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    /// `true` when the current time is inside the validity window.
    pub fn is_valid(&self) -> bool {
        let now = Self::now();
        now >= self.not_before && now <= self.not_after
    }

    /// `true` when the current time is inside the validity window and
    /// the certificate covers `domain`.
    pub fn is_valid_for(&self, domain: &str) -> bool {
        self.is_valid() && self.matches_domain(domain)
    }

    /// `true` when the certificate has expired.
    pub fn is_expired(&self) -> bool {
        Self::now() > self.not_after
    }

    /// Whole days until expiry (negative when expired; the division
    /// truncates toward zero, so a certificate that expired less than
    /// a day ago reports 0).
    pub fn days_until_expiry(&self) -> i64 {
        (self.not_after - Self::now()) / 86_400
    }

    /// Whole days between the start and the end of validity.
    pub fn lifespan_in_days(&self) -> i64 {
        (self.not_after - self.not_before) / 86_400
    }

    /// `true` when issuer and subject are the same distinguished name.
    /// This is a heuristic, the same one the upstream PHP package uses;
    /// it is not a cryptographic self-signature check.
    pub fn is_self_signed(&self) -> bool {
        self.issuer == self.subject
    }

    /// `true` when the signature algorithm uses SHA-1.
    pub fn uses_sha1(&self) -> bool {
        SHA1_SIGNATURE_OIDS.contains(&self.signature_algorithm_oid.as_str())
    }

    /// The primary domain: the first SAN DNS name, or the common name
    /// when there are no SAN DNS names.
    pub fn domain(&self) -> Option<String> {
        self.dns_names
            .first()
            .cloned()
            .or_else(|| self.common_name.clone())
    }

    /// Every domain the certificate covers: the SAN DNS names plus the
    /// common name when it is not already listed.
    pub fn domain_names(&self) -> Vec<String> {
        let mut names = self.dns_names.clone();
        if let Some(cn) = &self.common_name {
            if !names.contains(cn) {
                names.push(cn.clone());
            }
        }
        names
    }

    /// The covered domains other than the primary domain.
    pub fn additional_domains(&self) -> Vec<String> {
        let primary = self.domain();
        self.domain_names()
            .into_iter()
            .filter(|name| Some(name) != primary.as_ref())
            .collect()
    }

    /// Does the certificate cover `domain`? Checks the SAN DNS names
    /// (with `*.example.com` wildcard support) and falls back to the
    /// common name. A trailing dot and letter case are ignored.
    pub fn matches_domain(&self, domain: &str) -> bool {
        let domain = normalize_domain(domain);
        if domain.is_empty() {
            return false;
        }
        for name in self.domain_names() {
            if dns_matches(&normalize_domain(&name), &domain) {
                return true;
            }
        }
        false
    }

    /// Does the certificate cover the host of `url`? Accepts a full URL
    /// (`https://example.com:8443/path`), a bare host, or an IP address.
    /// This is a metadata query against the SANs, not TLS name
    /// verification. Malformed URLs return `false`.
    pub fn applies_to_url(&self, url: &str) -> bool {
        let Ok((host, _)) = parse_host_port(url) else {
            return false;
        };
        if let Ok(ip) = host.parse::<IpAddr>() {
            return self.ip_addresses.iter().any(|listed| {
                listed
                    .parse::<IpAddr>()
                    .map(|addr| addr == ip)
                    .unwrap_or(false)
            });
        }
        self.matches_domain(&host)
    }
}

fn hex_digest<D: sha1::Digest>(data: &[u8]) -> String {
    let mut hasher = D::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn normalize_domain(domain: &str) -> String {
    domain.trim().trim_end_matches('.').to_ascii_lowercase()
}

fn dns_matches(pattern: &str, domain: &str) -> bool {
    if pattern == domain {
        return true;
    }
    if let Some(suffix) = pattern.strip_prefix("*.") {
        if let Some((_, rest)) = domain.split_once('.') {
            return rest == suffix;
        }
    }
    false
}

/// Split a URL, bare host, or `host:port` string into `(host, port)`.
/// The scheme (when present) is ignored; only the host and port matter.
/// The default port is 443. IPv6 addresses must be bracketed
/// (`https://[::1]:8443/`); a bare `::1` is not a valid input.
fn parse_host_port(input: &str) -> Result<(String, u16), SslCertificateError> {
    let invalid = |why: &str| SslCertificateError::InvalidUrl(input.to_string(), why.to_string());
    let input = input.trim();
    if input.is_empty() {
        return Err(invalid("empty URL"));
    }
    let after_scheme = match input.split_once("://") {
        Some((_, rest)) => rest,
        None => input,
    };
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    // Strip userinfo if present.
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    if authority.is_empty() {
        return Err(invalid("missing host"));
    }
    if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, rest) = bracketed
            .split_once(']')
            .ok_or_else(|| invalid("unclosed IPv6 bracket"))?;
        if host.is_empty() {
            return Err(invalid("missing host"));
        }
        if rest.is_empty() {
            return Ok((host.to_string(), 443));
        }
        let port = rest
            .strip_prefix(':')
            .ok_or_else(|| invalid("unexpected characters after IPv6 address"))?;
        let port = port.parse::<u16>().map_err(|_| invalid("invalid port"))?;
        return Ok((host.to_string(), port));
    }
    match authority.rsplit_once(':') {
        Some((host, port_str)) if !host.is_empty() => {
            if port_str.is_empty() {
                return Err(invalid("missing port after colon"));
            }
            let port = port_str
                .parse::<u16>()
                .map_err(|_| invalid("invalid port"))?;
            Ok((host.to_string(), port))
        }
        _ => Ok((authority.to_string(), 443)),
    }
}

/// A verifier that accepts any certificate. Used only when a
/// [`Downloader`] is built with `verify(false)`. This is insecure by
/// design: it exists so callers can inspect expired or self-signed
/// certificates, exactly like the upstream `$verifyCertificate = false`
/// option. Never use it to decide whether a connection is trustworthy.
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
}

impl Default for Downloader {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(10),
            verify: true,
            ca_pem: None,
        }
    }
}

impl Downloader {
    /// A downloader with the defaults: 10 s timeout, verification on,
    /// the Mozilla roots shipped in `webpki-roots`.
    pub fn new() -> Self {
        Self::default()
    }

    /// How long a connect, read, or write may take. Values under 1 ms
    /// are clamped to 1 ms, because a zero timeout cannot connect.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout.max(Duration::from_millis(1));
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

    fn provider() -> Arc<rustls::crypto::CryptoProvider> {
        // Pin the crypto provider explicitly: the workspace may compile
        // rustls with both aws-lc-rs and ring (feature unification across
        // crates), in which case CryptoProvider::get_default() panics
        // because it cannot pick one. Using builder_with_provider avoids
        // the process-global default entirely.
        Arc::new(rustls::crypto::aws_lc_rs::default_provider())
    }

    fn build_config(&self) -> Result<rustls::ClientConfig, SslCertificateError> {
        let provider = Self::provider();
        let builder = rustls::ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
            .expect("TLS 1.2/1.3 are always available");
        if self.verify {
            let mut roots = rustls::RootCertStore::empty();
            match &self.ca_pem {
                Some(pem) => {
                    let mut found = 0;
                    for block in Pem::iter_from_buffer(pem.as_slice()) {
                        let block =
                            block.map_err(|e| SslCertificateError::InvalidPem(e.to_string()))?;
                        if block.label == "CERTIFICATE" {
                            roots
                                .add(rustls::pki_types::CertificateDer::from(block.contents))
                                .map_err(|e| {
                                    SslCertificateError::InvalidCertificate(e.to_string())
                                })?;
                            found += 1;
                        }
                    }
                    if found == 0 {
                        return Err(SslCertificateError::InvalidPem(
                            "no certificates found in CA bundle".to_string(),
                        ));
                    }
                }
                None => {
                    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
                }
            }
            Ok(builder.with_root_certificates(roots).with_no_client_auth())
        } else {
            let verifier = AcceptAllVerifier {
                schemes: provider
                    .signature_verification_algorithms
                    .supported_schemes(),
            };
            Ok(builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(verifier))
                .with_no_client_auth())
        }
    }

    fn connect(
        &self,
        host: &str,
        port: u16,
    ) -> Result<rustls::StreamOwned<rustls::ClientConnection, TcpStream>, SslCertificateError> {
        let host = host.trim().trim_end_matches('.');
        let config = self.build_config()?;
        let server_name = rustls::pki_types::ServerName::try_from(host.to_string())
            .map_err(|e| SslCertificateError::InvalidHost(host.to_string(), e.to_string()))?;
        let mut conn = rustls::ClientConnection::new(Arc::new(config), server_name)
            .map_err(|e| SslCertificateError::HandshakeFailed(host.to_string(), e.to_string()))?;
        let addrs: Vec<std::net::SocketAddr> = (host, port)
            .to_socket_addrs()
            .map_err(|e| SslCertificateError::ConnectionFailed {
                host: host.to_string(),
                port,
                source: e,
            })?
            .collect();
        if addrs.is_empty() {
            return Err(SslCertificateError::ConnectionFailed {
                host: host.to_string(),
                port,
                source: std::io::Error::new(std::io::ErrorKind::NotFound, "host did not resolve"),
            });
        }
        let mut last_err: Option<std::io::Error> = None;
        let mut sock = None;
        for addr in addrs {
            match TcpStream::connect_timeout(&addr, self.timeout) {
                Ok(s) => {
                    sock = Some(s);
                    break;
                }
                Err(e) => last_err = Some(e),
            }
        }
        let mut sock = sock.ok_or_else(|| SslCertificateError::ConnectionFailed {
            host: host.to_string(),
            port,
            source: last_err.unwrap_or_else(|| std::io::Error::other("connect failed")),
        })?;
        sock.set_read_timeout(Some(self.timeout)).ok();
        sock.set_write_timeout(Some(self.timeout)).ok();
        // Complete the handshake; the TLS alert on failure is surfaced
        // as an I/O error, which we translate.
        conn.complete_io(&mut sock)
            .map_err(|e| SslCertificateError::HandshakeFailed(host.to_string(), e.to_string()))?;
        Ok(rustls::StreamOwned::new(conn, sock))
    }

    fn fetch_chain(&self, host: &str, port: u16) -> Result<Vec<Certificate>, SslCertificateError> {
        let mut stream = self.connect(host, port)?;
        let certs = stream
            .conn
            .peer_certificates()
            .ok_or(SslCertificateError::NoCertificates)?;
        if certs.is_empty() {
            return Err(SslCertificateError::NoCertificates);
        }
        let mut out = Vec::with_capacity(certs.len());
        for cert in certs {
            out.push(Certificate::from_der(cert.as_ref())?);
        }
        // Best-effort clean shutdown; ignore errors.
        stream.conn.send_close_notify();
        Ok(out)
    }

    /// Fetch and parse the leaf certificate for `host` (port 443).
    pub fn for_host(&self, host: &str) -> Result<Certificate, SslCertificateError> {
        self.for_host_port(host, 443)
    }

    /// Fetch and parse the leaf certificate for `host` on `port`.
    pub fn for_host_port(&self, host: &str, port: u16) -> Result<Certificate, SslCertificateError> {
        self.chain_for_host_port(host, port)?
            .into_iter()
            .next()
            .ok_or(SslCertificateError::NoCertificates)
    }

    /// Fetch and parse the leaf certificate for the host in `url`
    /// (default port 443, or the port in the URL).
    pub fn for_url(&self, url: &str) -> Result<Certificate, SslCertificateError> {
        let (host, port) = parse_host_port(url)?;
        self.for_host_port(&host, port)
    }

    /// Fetch the full certificate chain presented by `host` (port 443),
    /// leaf first, in the order the server sent it.
    pub fn chain_for_host(&self, host: &str) -> Result<Vec<Certificate>, SslCertificateError> {
        self.chain_for_host_port(host, 443)
    }

    /// Fetch the full certificate chain presented by `host` on `port`,
    /// leaf first, in the order the server sent it.
    pub fn chain_for_host_port(
        &self,
        host: &str,
        port: u16,
    ) -> Result<Vec<Certificate>, SslCertificateError> {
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
    pub fn for_host(host: &str) -> Result<Certificate, SslCertificateError> {
        Downloader::new().for_host(host)
    }

    /// Fetch and parse the certificate for `host` on `port`.
    pub fn for_host_port(host: &str, port: u16) -> Result<Certificate, SslCertificateError> {
        Downloader::new().for_host_port(host, port)
    }

    /// Fetch and parse the certificate for the host in `url`
    /// (default port 443, or the port in the URL).
    pub fn for_url(url: &str) -> Result<Certificate, SslCertificateError> {
        Downloader::new().for_url(url)
    }

    /// Fetch the full certificate chain presented by `host` (port 443),
    /// leaf first.
    pub fn download_chain(host: &str) -> Result<Vec<Certificate>, SslCertificateError> {
        Downloader::new().chain_for_host(host)
    }

    /// Fetch the full certificate chain presented by `host` on `port`,
    /// leaf first.
    pub fn download_chain_port(
        host: &str,
        port: u16,
    ) -> Result<Vec<Certificate>, SslCertificateError> {
        Downloader::new().chain_for_host_port(host, port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// Generate a self-signed cert with the openssl CLI and return its
    /// DER bytes. Skipped (test passes vacuously) if openssl is missing.
    fn self_signed_der() -> Option<Vec<u8>> {
        make_cert_der(
            "example.com",
            "DNS:example.com,DNS:www.example.com,DNS:*.wild.example.com",
            false,
            "sha256",
        )
    }

    /// Generate a self-signed cert; `ca` adds a CA basic constraint,
    /// `digest` picks the signing digest (`sha256` or `sha1`).
    fn make_cert_der(cn: &str, san: &str, ca: bool, digest: &str) -> Option<Vec<u8>> {
        // Unique directory per call: unit tests run in parallel in one
        // process and would otherwise overwrite each other's files.
        static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("rupirate-ssl-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).ok()?;
        let key = dir.join("key.pem");
        let cert = dir.join("cert.pem");
        let mut args: Vec<String> = vec![
            "req".into(),
            "-x509".into(),
            "-newkey".into(),
            "rsa:2048".into(),
            "-keyout".into(),
            key.to_string_lossy().into_owned(),
            "-out".into(),
            cert.to_string_lossy().into_owned(),
            "-days".into(),
            "365".into(),
            "-nodes".into(),
            "-subj".into(),
            format!("/CN={cn}/O=Rupirate Test"),
        ];
        if !san.is_empty() {
            args.push("-addext".into());
            args.push(format!("subjectAltName={san}"));
        }
        if ca {
            args.push("-addext".into());
            args.push("basicConstraints=critical,CA:TRUE".into());
        } else {
            // `openssl req -x509` marks the cert a CA by default; pin it
            // down so a plain self-signed cert is not a CA cert.
            args.push("-addext".into());
            args.push("basicConstraints=critical,CA:FALSE".into());
        }
        args.push(format!("-{digest}"));
        let status = Command::new("openssl").args(&args).output().ok()?;
        if !status.status.success() {
            let _ = std::fs::remove_dir_all(&dir);
            return None;
        }
        let der = Command::new("openssl")
            .args(["x509", "-in", cert.to_str()?, "-outform", "DER"])
            .output()
            .ok()?;
        let _ = std::fs::remove_dir_all(&dir);
        if der.status.success() {
            Some(der.stdout)
        } else {
            None
        }
    }

    #[test]
    fn parses_a_self_signed_certificate() {
        let Some(der) = self_signed_der() else {
            return; // openssl not available here; nothing to test
        };
        let cert = Certificate::from_der(&der).unwrap();
        assert!(cert.subject.contains("example.com"));
        assert!(cert.is_valid());
        assert!(!cert.is_expired());
        assert!(cert.days_until_expiry() > 300);
        assert_eq!(cert.lifespan_in_days(), 365);
        assert_eq!(cert.dns_names.len(), 3);
        assert!(cert.dns_names.contains(&"example.com".to_string()));
        assert!(cert.dns_names.contains(&"www.example.com".to_string()));
        assert_eq!(cert.common_name.as_deref(), Some("example.com"));
        assert_eq!(cert.domain().as_deref(), Some("example.com"));
        assert_eq!(
            cert.additional_domains(),
            vec!["www.example.com", "*.wild.example.com"]
        );
        assert!(!cert.der().is_empty());
        assert_eq!(cert.organization.as_deref(), Some("Rupirate Test"));
        assert_eq!(cert.subject_organization.as_deref(), Some("Rupirate Test"));
        assert!(cert.is_self_signed());
        assert!(!cert.uses_sha1());
        assert!(!cert.is_ca);
        assert!(!cert.is_pre_certificate);
        assert_eq!(cert.public_key_algorithm, "rsaEncryption");
        assert_eq!(cert.public_key_size, Some(2048));
        assert!(cert.signature_algorithm.contains("sha256"));
        assert!(!cert.serial_number.is_empty());
        assert!(cert.serial_number.chars().all(|c| c.is_ascii_digit()));
        assert_eq!(cert.sha256_fingerprint.len(), 64);
        assert_eq!(cert.sha1_fingerprint.len(), 40);
        assert!(cert
            .sha256_fingerprint
            .chars()
            .all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn ca_certificate_reports_is_ca() {
        let Some(der) = make_cert_der("Rupirate Test CA", "", true, "sha256") else {
            return;
        };
        let cert = Certificate::from_der(&der).unwrap();
        assert!(cert.is_ca);
        assert!(cert.is_self_signed());
    }

    #[test]
    fn sha1_signed_certificate_reports_uses_sha1() {
        let Some(der) = make_cert_der("example.com", "DNS:example.com", false, "sha1") else {
            return;
        };
        let cert = Certificate::from_der(&der).unwrap();
        assert!(cert.uses_sha1());
    }

    #[test]
    fn pem_round_trip() {
        let Some(der) = self_signed_der() else {
            return;
        };
        let cert = Certificate::from_der(&der).unwrap();
        let pem = cert.to_pem();
        assert!(pem.starts_with("-----BEGIN CERTIFICATE-----"));
        let back = Certificate::from_pem(pem.as_bytes()).unwrap();
        assert_eq!(back.serial_number, cert.serial_number);
        assert_eq!(back.sha256_fingerprint, cert.sha256_fingerprint);
        assert_eq!(back.subject, cert.subject);
        let via_str = Certificate::from_pem_str(&pem).unwrap();
        assert_eq!(via_str.serial_number, cert.serial_number);
    }

    #[test]
    fn pem_with_key_block_before_cert_still_parses() {
        let Some(der) = self_signed_der() else {
            return;
        };
        let cert = Certificate::from_der(&der).unwrap();
        let mixed = format!(
            "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n{}",
            cert.to_pem()
        );
        let back = Certificate::from_pem(mixed.as_bytes()).unwrap();
        assert_eq!(back.serial_number, cert.serial_number);
    }

    #[test]
    fn to_json_is_valid_json_with_expected_fields() {
        let Some(der) = self_signed_der() else {
            return;
        };
        let cert = Certificate::from_der(&der).unwrap();
        let json: serde_json::Value = serde_json::from_str(&cert.to_json()).unwrap();
        assert_eq!(json["common_name"], "example.com");
        assert_eq!(json["is_valid"], true);
        assert_eq!(json["is_self_signed"], true);
        assert_eq!(json["sha256_fingerprint"], cert.sha256_fingerprint);
        assert_eq!(json["dns_names"][0], "example.com");
    }

    #[test]
    fn domain_matching_with_wildcards() {
        let Some(der) = self_signed_der() else {
            return;
        };
        let cert = Certificate::from_der(&der).unwrap();
        assert!(cert.matches_domain("example.com"));
        assert!(cert.matches_domain("www.example.com"));
        assert!(cert.matches_domain("api.wild.example.com"));
        assert!(cert.matches_domain("EXAMPLE.COM"));
        assert!(cert.matches_domain("example.com."));
        assert!(!cert.matches_domain("other.com"));
        assert!(!cert.matches_domain("deep.api.wild.example.com"));
        assert!(!cert.matches_domain(""));
        assert!(cert.is_valid_for("example.com"));
        assert!(!cert.is_valid_for("other.com"));
        assert!(cert.applies_to_url("https://www.example.com:8443/some/path"));
        assert!(cert.applies_to_url("example.com"));
        assert!(!cert.applies_to_url("https://other.com/"));
        assert!(!cert.applies_to_url("not a url :::"));
    }

    #[test]
    fn invalid_der_is_an_error() {
        assert!(matches!(
            Certificate::from_der(b"not a certificate").unwrap_err(),
            SslCertificateError::InvalidCertificate(_)
        ));
        assert!(matches!(
            Certificate::from_der(b"").unwrap_err(),
            SslCertificateError::InvalidCertificate(_)
        ));
    }

    #[test]
    fn trailing_data_after_der_is_rejected() {
        let Some(mut der) = self_signed_der() else {
            return;
        };
        der.extend_from_slice(b"trailing garbage");
        assert!(matches!(
            Certificate::from_der(&der).unwrap_err(),
            SslCertificateError::InvalidCertificate(_)
        ));
    }

    #[test]
    fn pem_without_a_certificate_is_an_error() {
        assert!(matches!(
            Certificate::from_pem(
                b"-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n"
            )
            .unwrap_err(),
            SslCertificateError::InvalidCertificate(_)
        ));
        assert!(matches!(
            Certificate::from_pem(b"not pem at all").unwrap_err(),
            SslCertificateError::InvalidCertificate(_)
        ));
    }

    #[test]
    fn expired_certificate_reports_expired() {
        // A certificate whose validity window ended in 2020.
        let Some(der) = self_signed_der() else {
            return;
        };
        let mut cert = Certificate::from_der(&der).unwrap();
        cert.not_after = 1_577_836_800; // 2020-01-01
        cert.not_before = 1_546_300_800; // 2019-01-01
        assert!(cert.is_expired());
        assert!(!cert.is_valid());
        assert!(cert.days_until_expiry() < 0);
    }

    #[test]
    fn invalid_host_is_an_error() {
        // An empty host cannot be a TLS server name.
        assert!(matches!(
            SslCertificate::for_host("").unwrap_err(),
            SslCertificateError::InvalidHost(..)
        ));
        assert!(matches!(
            SslCertificate::for_host("not a host!!!").unwrap_err(),
            SslCertificateError::InvalidHost(..)
        ));
    }

    #[test]
    fn invalid_url_is_an_error() {
        assert!(matches!(
            SslCertificate::for_url("").unwrap_err(),
            SslCertificateError::InvalidUrl(..)
        ));
        assert!(matches!(
            SslCertificate::for_url("https://").unwrap_err(),
            SslCertificateError::InvalidUrl(..)
        ));
        assert!(matches!(
            SslCertificate::for_url("https://example.com:notaport/").unwrap_err(),
            SslCertificateError::InvalidUrl(..)
        ));
    }

    #[test]
    fn unreachable_host_reports_connection_failed() {
        // 127.0.0.1:1 refuses connections.
        let err = SslCertificate::for_host_port("127.0.0.1", 1).unwrap_err();
        assert!(matches!(err, SslCertificateError::ConnectionFailed { .. }));
        let err = SslCertificate::for_host_port("127.0.0.1", 0).unwrap_err();
        assert!(matches!(err, SslCertificateError::ConnectionFailed { .. }));
    }

    #[test]
    fn url_parsing_extracts_host_and_port() {
        assert_eq!(
            parse_host_port("https://example.com").unwrap(),
            ("example.com".to_string(), 443)
        );
        assert_eq!(
            parse_host_port("https://example.com:8443/path?x=1").unwrap(),
            ("example.com".to_string(), 8443)
        );
        assert_eq!(
            parse_host_port("example.com:8443").unwrap(),
            ("example.com".to_string(), 8443)
        );
        assert_eq!(
            parse_host_port("example.com").unwrap(),
            ("example.com".to_string(), 443)
        );
        assert_eq!(
            parse_host_port("https://[::1]:8443/").unwrap(),
            ("::1".to_string(), 8443)
        );
        assert_eq!(
            parse_host_port("https://user@example.com/").unwrap(),
            ("example.com".to_string(), 443)
        );
        assert!(parse_host_port("https://example.com:notaport/").is_err());
        assert!(parse_host_port("https://[::1/").is_err());
        assert!(parse_host_port("").is_err());
    }

    /// Live network test: fetch a real certificate. Ignored by default
    /// because it needs internet access; run with
    /// `cargo test -p rupirate-ssl-certificate -- --ignored`.
    #[test]
    #[ignore]
    fn live_fetch_of_example_com() {
        let cert = SslCertificate::for_host("example.com").unwrap();
        assert!(cert.is_valid());
        assert!(cert.matches_domain("example.com"));
    }
}
