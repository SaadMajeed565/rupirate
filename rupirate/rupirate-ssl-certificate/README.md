# rupirate-ssl-certificate

[![crates.io](https://img.shields.io/crates/v/rupirate-ssl-certificate.svg)](https://crates.io/crates/rupirate-ssl-certificate)
[![downloads](https://img.shields.io/crates/d/rupirate-ssl-certificate.svg)](https://crates.io/crates/rupirate-ssl-certificate)
[![license](https://img.shields.io/crates/l/rupirate-ssl-certificate.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-ssl-certificate/LICENSE)
[![docs.rs](https://docs.rs/rupirate-ssl-certificate/badge.svg)](https://docs.rs/rupirate-ssl-certificate)

Fetch and validate SSL certificates for a host. You give it a host name and it opens a TLS connection, reads the certificate the server presents, and tells you whether it is valid, when it expires, and which domains it covers. Built on rustls and x509-parser.
 It also loads certificates from files and strings, so you can inspect a certificate you already have without opening a connection at all. It is plain Rust with no framework dependency, so it works in any program that needs to watch certificates.

## Features

- Fetch the leaf certificate for a host, port, or URL, with chain verification against the Mozilla roots.
- Download the full presented chain, leaf first, in server order.
- Load certificates from a file (PEM or DER), a PEM string, or raw DER bytes, with no network access.
- Validity checks: dates, expiry, days until expiry, lifespan, and domain coverage with wildcard support.
- Full metadata: issuer and subject, serial number, SHA-1 and SHA-256 fingerprints, signature and public key algorithms, organizations, SAN DNS names and IP addresses.
- Configurable overall timeout (DNS included), verification off for inspecting expired or self-signed certificates, and custom CA bundles for private CAs.
- SSRF guard: hosts resolving to private, loopback, or link-local addresses are refused unless you call `allow_private_addresses(true)`.
- IP address hosts and IP SANs, so you can check a certificate served on a bare IP.
- Export back to PEM or to JSON.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["ssl_certificate"] }
```

```bash
# Or with cargo:
cargo add rupirate --features ssl_certificate
```

Examples use the facade paths (`rupirate::ssl_certificate::`). If you installed the crate directly, use `rupirate_ssl_certificate::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-ssl-certificate = "0.3.0"
```


## Quick Start

Fetch a host's certificate, check it, and warn before it expires:

```rust
use rupirate::ssl_certificate::{Error, SslCertificate};

fn check_example_com() -> Result<(), Error> {
    let cert = SslCertificate::for_host("example.com")?;

    println!("valid: {}", cert.is_valid());
    println!("issuer: {}", cert.issuer_common_name.as_deref().unwrap_or(""));
    println!("expires in {} days", cert.days_until_expiry());
    println!("covers example.com: {}", cert.matches_domain("example.com"));
    println!("SHA-256: {}", cert.sha256_fingerprint);

    // Warn before the certificate expires.
    if cert.days_until_expiry() < 30 {
        println!("WARNING: certificate expires soon");
    }

    // Or check the whole chain the server sends.
    let chain = SslCertificate::download_chain("example.com")?;
    println!("chain length: {}", chain.len());
    Ok(())
}
```

## Configuration

This crate has no environment variables, no config file, and no service provider. You configure everything on the `Downloader`:

| Setting | Default |
| --- | --- |
| `timeout` | 10 seconds, overall |
| `verify` | `true` |
| `with_ca_pem` | Mozilla roots |
| `allow_private_addresses` | `false` |


## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-ssl-certificate/DOCUMENTATION.md) for the full guide: fetching by host and URL, the `Downloader` builder, chains, loading from files, validity and domain checks, certificate details, and exporting.

## Limitations

- `is_valid` checks dates only; `is_valid_for` adds domain coverage. It does not establish trust for a certificate loaded from a file or string, which was never chain verified.
- Revocation is not checked. There is no CRL or OCSP support, although the responder and CRL URLs are exposed on the certificate.
- Verification of a private CA needs `with_ca_pem`. The Mozilla roots cannot verify certificates your own CA signed.
- The API is blocking. There is no async download; run it on a worker thread if you call it from async code. Internal hosts need `allow_private_addresses(true)`, and internationalized names must be passed in punycode form.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-ssl-certificate/LICENSE).
