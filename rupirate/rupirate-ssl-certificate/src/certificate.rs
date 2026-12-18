//! A parsed X.509 certificate and its metadata queries.

use std::io::Read as _;
use std::net::IpAddr;
use std::path::Path;

use x509_parser::objects::{oid2sn, oid_registry};
use x509_parser::pem::Pem;
use x509_parser::prelude::*;

use crate::host::parse_host_port;
use crate::{Error, MAX_CERTIFICATE_BYTES};

/// OIDs of signature algorithms that use SHA-1.
const SHA1_SIGNATURE_OIDS: [&str; 3] = [
    "1.2.840.113549.1.1.5", // sha1WithRSAEncryption
    "1.2.840.10045.4.1",    // ecdsa-with-SHA1
    "1.2.840.10040.4.3",    // dsa-with-sha1
];

/// OID of the Certificate Transparency pre-certificate poison extension.
const CT_POISON_OID: &str = "1.3.6.1.4.1.11129.2.4.3";

/// Where a moment sits relative to a certificate's validity window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Validity {
    /// The window has not started yet.
    NotYetValid,
    /// Inside the window.
    Valid,
    /// The window has ended.
    Expired,
}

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
    /// Basic-constraints path length limit for a CA, when present.
    pub path_len_constraint: Option<u32>,
    /// Key-usage names (`"digital_signature"`, `"key_cert_sign"`, ...),
    /// empty when the extension is absent.
    pub key_usage: Vec<String>,
    /// Extended-key-usage names (`"server_auth"`, `"client_auth"`, ...,
    /// plus dotted OIDs for anything else).
    pub extended_key_usage: Vec<String>,
    /// Subject key identifier, lowercase hex, when present.
    pub subject_key_identifier: Option<String>,
    /// Authority key identifier, lowercase hex, when present.
    pub authority_key_identifier: Option<String>,
    /// OCSP responder URLs from authority information access.
    pub ocsp_responders: Vec<String>,
    /// CA issuer URLs from authority information access.
    pub ca_issuer_urls: Vec<String>,
    /// CRL distribution point URLs.
    pub crl_distribution_points: Vec<String>,
    /// Dotted OID of the signature algorithm, kept so [`Certificate::uses_sha1`]
    /// does not have to map the algorithm name back to an OID.
    signature_algorithm_oid: String,
}

impl Certificate {
    /// Parse a certificate from DER bytes. Trailing data after the
    /// certificate is rejected.
    pub fn from_der(der: &[u8]) -> Result<Self, Error> {
        if der.len() > MAX_CERTIFICATE_BYTES {
            return Err(Error::TooLarge {
                limit: MAX_CERTIFICATE_BYTES,
            });
        }
        // A hostile certificate must not panic the caller through the
        // parser: any parser panic becomes InvalidCertificate.
        let owned = der.to_vec();
        std::panic::catch_unwind(move || {
            let (rest, cert) = X509Certificate::from_der(&owned)
                .map_err(|e| Error::InvalidCertificate(e.to_string()))?;
            if !rest.is_empty() {
                return Err(Error::InvalidCertificate(
                    "trailing data after certificate".to_string(),
                ));
            }
            Self::from_parsed(&cert, &owned)
        })
        .unwrap_or_else(|_| {
            Err(Error::InvalidCertificate(
                "certificate parser rejected the input".to_string(),
            ))
        })
    }

    /// Parse the first certificate in PEM data. Leading text and other
    /// PEM blocks (for example a private key) are skipped.
    pub fn from_pem(pem: &[u8]) -> Result<Self, Error> {
        if pem.len() > MAX_CERTIFICATE_BYTES {
            return Err(Error::TooLarge {
                limit: MAX_CERTIFICATE_BYTES,
            });
        }
        // Stop at the first certificate: a malformed block after it
        // must not make a readable certificate unreadable.
        for block in Pem::iter_from_buffer(pem) {
            let block = block.map_err(|e| Error::InvalidPem(e.to_string()))?;
            if block.label == "CERTIFICATE" || block.label == "TRUSTED CERTIFICATE" {
                return Self::from_der(&block.contents);
            }
        }
        Err(Error::InvalidCertificate(
            "no certificate found in PEM data".to_string(),
        ))
    }

    /// Parse the first certificate in a PEM string.
    pub fn from_pem_str(pem: &str) -> Result<Self, Error> {
        Self::from_pem(pem.as_bytes())
    }

    /// Parse every certificate in PEM data, in order.
    pub fn all_from_pem(pem: &[u8]) -> Result<Vec<Self>, Error> {
        if pem.len() > MAX_CERTIFICATE_BYTES {
            return Err(Error::TooLarge {
                limit: MAX_CERTIFICATE_BYTES,
            });
        }
        let mut certs = Vec::new();
        for block in Pem::iter_from_buffer(pem) {
            let block = block.map_err(|e| Error::InvalidPem(e.to_string()))?;
            if block.label == "CERTIFICATE" || block.label == "TRUSTED CERTIFICATE" {
                certs.push(Self::from_der(&block.contents)?);
            }
        }
        Ok(certs)
    }

    /// Load a certificate from a file. PEM files (starting with
    /// `-----BEGIN`) and raw DER files are both accepted; for PEM files
    /// the first certificate is used.
    pub fn from_file(path: &Path) -> Result<Self, Error> {
        let file = std::fs::File::open(path).map_err(|e| Error::CannotReadFile {
            path: path.to_string_lossy().into_owned(),
            source: e,
        })?;
        let mut bytes = Vec::new();
        file.take((MAX_CERTIFICATE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| Error::CannotReadFile {
                path: path.to_string_lossy().into_owned(),
                source: e,
            })?;
        if bytes.len() > MAX_CERTIFICATE_BYTES {
            return Err(Error::TooLarge {
                limit: MAX_CERTIFICATE_BYTES,
            });
        }
        let trimmed = bytes
            .iter()
            .position(|b| !b.is_ascii_whitespace())
            .map(|i| &bytes[i..])
            .unwrap_or(&bytes[..]);
        // OpenSSL text dumps put a human-readable preamble before the
        // PEM block; the marker anywhere means PEM.
        if trimmed.starts_with(b"-----BEGIN")
            || bytes
                .windows(b"-----BEGIN CERTIFICATE-----".len())
                .any(|w| w == b"-----BEGIN CERTIFICATE-----")
        {
            Self::from_pem(&bytes)
        } else {
            Self::from_der(&bytes)
        }
    }

    fn from_parsed(cert: &X509Certificate<'_>, der: &[u8]) -> Result<Self, Error> {
        let validity = cert.validity();
        let mut dns_names = Vec::new();
        let mut ip_addresses = Vec::new();
        if let Ok(Some(san)) = cert.subject_alternative_name() {
            for name in san.value.general_names.iter() {
                match name {
                    GeneralName::DNSName(dns) => dns_names.push(strip_controls(dns)),
                    GeneralName::IPAddress(bytes) => {
                        if bytes.len() == 4 || bytes.len() == 8 {
                            // 8 bytes is address + netmask; keep the address.
                            ip_addresses.push(
                                IpAddr::from([bytes[0], bytes[1], bytes[2], bytes[3]]).to_string(),
                            );
                        } else if bytes.len() == 16 || bytes.len() == 32 {
                            let mut octets = [0u8; 16];
                            octets.copy_from_slice(&bytes[..16]);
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
        let mut path_len_constraint = None;
        let mut key_usage = Vec::new();
        let mut extended_key_usage = Vec::new();
        let mut subject_key_identifier = None;
        let mut authority_key_identifier = None;
        let mut ocsp_responders = Vec::new();
        let mut ca_issuer_urls = Vec::new();
        let mut crl_distribution_points = Vec::new();
        for ext in cert.iter_extensions() {
            match &ext.parsed_extension() {
                ParsedExtension::BasicConstraints(bc) => {
                    path_len_constraint = bc.path_len_constraint;
                }
                ParsedExtension::KeyUsage(ku) => {
                    for (flag, name) in [
                        (ku.digital_signature(), "digital_signature"),
                        (ku.non_repudiation(), "non_repudiation"),
                        (ku.key_encipherment(), "key_encipherment"),
                        (ku.data_encipherment(), "data_encipherment"),
                        (ku.key_agreement(), "key_agreement"),
                        (ku.key_cert_sign(), "key_cert_sign"),
                        (ku.crl_sign(), "crl_sign"),
                        (ku.encipher_only(), "encipher_only"),
                        (ku.decipher_only(), "decipher_only"),
                    ] {
                        if flag {
                            key_usage.push(name.to_string());
                        }
                    }
                }
                ParsedExtension::ExtendedKeyUsage(eku) => {
                    for (flag, name) in [
                        (eku.any, "any"),
                        (eku.server_auth, "server_auth"),
                        (eku.client_auth, "client_auth"),
                        (eku.code_signing, "code_signing"),
                        (eku.email_protection, "email_protection"),
                        (eku.time_stamping, "time_stamping"),
                        (eku.ocsp_signing, "ocsp_signing"),
                    ] {
                        if flag {
                            extended_key_usage.push(name.to_string());
                        }
                    }
                    for oid in &eku.other {
                        extended_key_usage.push(oid.to_string());
                    }
                }
                ParsedExtension::SubjectKeyIdentifier(ki) => {
                    subject_key_identifier = Some(hex_bytes(ki.0));
                }
                ParsedExtension::AuthorityKeyIdentifier(aki) => {
                    authority_key_identifier =
                        aki.key_identifier.as_ref().map(|ki| hex_bytes(ki.0));
                }
                ParsedExtension::AuthorityInfoAccess(aia) => {
                    for desc in aia.iter() {
                        if let GeneralName::URI(uri) = desc.access_location {
                            match desc.access_method.to_string().as_str() {
                                "1.3.6.1.5.5.7.48.1" => ocsp_responders.push(uri.to_string()),
                                "1.3.6.1.5.5.7.48.2" => ca_issuer_urls.push(uri.to_string()),
                                _ => {}
                            }
                        }
                    }
                }
                ParsedExtension::CRLDistributionPoints(points) => {
                    for point in points.iter() {
                        if let Some(DistributionPointName::FullName(names)) =
                            &point.distribution_point
                        {
                            for name in names {
                                if let GeneralName::URI(uri) = name {
                                    crl_distribution_points.push(uri.to_string());
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let sha1_fingerprint = hex_digest::<sha1::Sha1>(der);
        let sha256_fingerprint = hex_digest::<sha2::Sha256>(der);
        Ok(Self {
            der: der.to_vec(),
            subject: strip_controls(&cert.subject().to_string()),
            issuer: strip_controls(&cert.issuer().to_string()),
            not_before: validity.not_before.timestamp(),
            not_after: validity.not_after.timestamp(),
            dns_names,
            ip_addresses,
            common_name: common_name.map(|v| strip_controls(&v)),
            issuer_common_name: issuer_common_name.map(|v| strip_controls(&v)),
            organization: organization.map(|v| strip_controls(&v)),
            subject_organization: subject_organization.map(|v| strip_controls(&v)),
            serial_number: tbs.serial.to_string(),
            signature_algorithm,
            public_key_algorithm,
            public_key_size,
            sha1_fingerprint,
            sha256_fingerprint,
            is_pre_certificate,
            is_ca: cert.is_ca(),
            path_len_constraint,
            key_usage,
            extended_key_usage,
            subject_key_identifier,
            authority_key_identifier,
            ocsp_responders,
            ca_issuer_urls,
            crl_distribution_points,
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
            "key_usage": self.key_usage,
            "extended_key_usage": self.extended_key_usage,
            "path_len_constraint": self.path_len_constraint,
            "ocsp_responders": self.ocsp_responders,
            "ca_issuer_urls": self.ca_issuer_urls,
            "crl_distribution_points": self.crl_distribution_points,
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

    /// Where the current time sits relative to the validity window.
    /// Note this is dates only: it does not establish trust.
    pub fn validity(&self) -> Validity {
        self.validity_at(Self::now())
    }

    /// Where a Unix timestamp sits relative to the validity window.
    pub fn validity_at(&self, timestamp: i64) -> Validity {
        if timestamp < self.not_before {
            Validity::NotYetValid
        } else if timestamp > self.not_after {
            Validity::Expired
        } else {
            Validity::Valid
        }
    }

    /// `true` when `timestamp` (Unix seconds) is inside the window.
    pub fn is_valid_at(&self, timestamp: i64) -> bool {
        self.validity_at(timestamp) == Validity::Valid
    }

    /// Whole days from `timestamp` until expiry (negative when past).
    pub fn days_until_expiry_at(&self, timestamp: i64) -> i64 {
        self.not_after.saturating_sub(timestamp) / 86_400
    }

    /// `true` when the certificate expires within `window` from now
    /// (already-expired certificates also return `true`).
    pub fn expires_within(&self, window: std::time::Duration) -> bool {
        self.not_after.saturating_sub(Self::now())
            <= i64::try_from(window.as_secs()).unwrap_or(i64::MAX)
    }

    /// SHA-256 fingerprint in the colon-separated uppercase form tools
    /// such as `openssl x509 -fingerprint` print.
    pub fn sha256_fingerprint_colon(&self) -> String {
        colon_hex(&self.sha256_fingerprint)
    }

    /// SHA-1 fingerprint in colon-separated uppercase form.
    pub fn sha1_fingerprint_colon(&self) -> String {
        colon_hex(&self.sha1_fingerprint)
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
        self.not_after.saturating_sub(Self::now()) / 86_400
    }

    /// Whole days between the start and the end of validity.
    pub fn lifespan_in_days(&self) -> i64 {
        self.not_after.saturating_sub(self.not_before) / 86_400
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

    /// Every domain the certificate covers: the SAN DNS names, or the
    /// common name when there are no SAN DNS names.
    pub fn domain_names(&self) -> Vec<String> {
        // The common name is a fallback only when the certificate has no
        // SAN DNS names. When SANs exist, a CN naming another host must
        // not widen coverage (modern TLS verification ignores the CN).
        if !self.dns_names.is_empty() {
            return self.dns_names.clone();
        }
        self.common_name.clone().into_iter().collect()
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
        if domain.is_empty() || domain.split('.').any(str::is_empty) {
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

fn colon_hex(hex: &str) -> String {
    hex.as_bytes()
        .chunks(2)
        .map(|pair| std::str::from_utf8(pair).unwrap_or("").to_ascii_uppercase())
        .collect::<Vec<_>>()
        .join(":")
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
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

/// A hostile certificate must not smuggle terminal escapes or forged
/// log lines through its distinguished names: control characters in
/// display fields become spaces.
fn strip_controls(value: &str) -> String {
    value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
