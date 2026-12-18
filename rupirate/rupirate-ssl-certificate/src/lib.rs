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

use std::net::IpAddr;

use thiserror::Error;

mod certificate;
mod downloader;
mod host;

pub use certificate::{Certificate, Validity};
pub use downloader::{CertificateChain, Downloader, FetchReport, SslCertificate};

/// Errors that can occur while fetching or parsing a certificate.
#[derive(Debug, Error)]
pub enum Error {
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
    /// The host resolved to a non-public address and the downloader was
    /// not told to allow private addresses. This is the SSRF guard:
    /// a caller-supplied host must not reach loopback, LAN, or cloud
    /// metadata addresses by default.
    #[error("refusing to connect to non-public address {addr} for host {host:?}; call allow_private_addresses(true) to permit it")]
    BlockedAddress {
        /// The requested host.
        host: String,
        /// The resolved non-public address.
        addr: IpAddr,
    },
    /// The whole fetch (DNS, connect, and handshake) exceeded the
    /// configured timeout.
    #[error("fetching the certificate for {host}:{port} timed out")]
    Timeout {
        /// The host.
        host: String,
        /// The port.
        port: u16,
    },
    /// Certificate or PEM input larger than [`MAX_CERTIFICATE_BYTES`].
    #[error("certificate input exceeds the {limit} byte size limit")]
    TooLarge {
        /// The byte limit that was exceeded.
        limit: usize,
    },
}

/// The pre-0.2 name of [`Error`].
#[deprecated(since = "0.2.0", note = "use Error")]
pub type SslCertificateError = Error;

/// Largest certificate, PEM bundle, or certificate file this crate reads
/// in one go. Real certificates are a few KiB; the cap keeps a hostile
/// file or bundle from being buffered without bound.
pub const MAX_CERTIFICATE_BYTES: usize = 1_048_576;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::parse_host_port;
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
            Error::InvalidCertificate(_)
        ));
        assert!(matches!(
            Certificate::from_der(b"").unwrap_err(),
            Error::InvalidCertificate(_)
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
            Error::InvalidCertificate(_)
        ));
    }

    #[test]
    fn pem_without_a_certificate_is_an_error() {
        assert!(matches!(
            Certificate::from_pem(
                b"-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n"
            )
            .unwrap_err(),
            Error::InvalidCertificate(_)
        ));
        assert!(matches!(
            Certificate::from_pem(b"not pem at all").unwrap_err(),
            Error::InvalidCertificate(_)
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
            Error::InvalidHost(..)
        ));
        assert!(matches!(
            SslCertificate::for_host("not a host!!!").unwrap_err(),
            Error::InvalidHost(..)
        ));
    }

    #[test]
    fn invalid_url_is_an_error() {
        assert!(matches!(
            SslCertificate::for_url("").unwrap_err(),
            Error::InvalidUrl(..)
        ));
        assert!(matches!(
            SslCertificate::for_url("https://").unwrap_err(),
            Error::InvalidUrl(..)
        ));
        assert!(matches!(
            SslCertificate::for_url("https://example.com:notaport/").unwrap_err(),
            Error::InvalidUrl(..)
        ));
    }

    #[test]
    fn unreachable_host_reports_connection_failed() {
        // Loopback is blocked by default (SSRF guard)...
        let err = SslCertificate::for_host_port("127.0.0.1", 1).unwrap_err();
        assert!(matches!(err, Error::BlockedAddress { .. }));
        // ...and refused as a connection failure when explicitly allowed.
        let err = Downloader::new()
            .allow_private_addresses(true)
            .for_host_port("127.0.0.1", 1)
            .unwrap_err();
        assert!(matches!(err, Error::ConnectionFailed { .. }));
        let err = SslCertificate::for_host_port("127.0.0.1", 0).unwrap_err();
        assert!(matches!(
            err,
            Error::InvalidUrl(..) | Error::InvalidHost(..)
        ));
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
