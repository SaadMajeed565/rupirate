# rupirate-ssl-certificate

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Fetching a Certificate](#fetching-a-certificate)
  - [Fetching by host](#fetching-by-host)
  - [Fetching by URL](#fetching-by-url)
- [The Downloader Builder](#the-downloader-builder)
  - [Timeouts](#timeouts)
  - [Turning verification off](#turning-verification-off)
  - [Trusting a private CA](#trusting-a-private-ca)
- [Downloading the Chain](#downloading-the-chain)
- [Loading from a File or String](#loading-from-a-file-or-string)
  - [Loading from a file](#loading-from-a-file)
  - [Loading from PEM or DER](#loading-from-pem-or-der)
- [Validity Checks](#validity-checks)
- [Domain Coverage](#domain-coverage)
- [Certificate Details](#certificate-details)
- [Exporting a Certificate](#exporting-a-certificate)
- [Errors](#errors)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [SslCertificate and Downloader](#sslcertificate-and-downloader)
  - [Certificate](#certificate)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You use this crate when you need to know something about a TLS certificate: whether it is still valid, when it expires, who issued it, and which domains it covers. The typical use is monitoring, where a job checks your hosts every day and warns you before a certificate expires.

The crate has three pieces. `SslCertificate` is the simple entry point for one call. `Downloader` is the configurable builder behind it. `Certificate` is the parsed certificate itself, with its fields and checks.

The running example in this guide checks `example.com`. You fetch its certificate, read the expiry, and confirm it covers the domain.

Examples use the facade paths (`rupirate::ssl_certificate::`). If you installed the crate directly, swap the prefix for `rupirate_ssl_certificate::` and every example works unchanged.

```rust
use rupirate::ssl_certificate::SslCertificate;

let cert = SslCertificate::for_host("example.com").unwrap();
assert!(cert.is_valid());
assert!(cert.matches_domain("example.com"));
```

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


The crate is framework agnostic plain Rust. It has no Laravel Rust dependency, no service provider, and nothing to migrate. It works in any Rust program, including a binary that only checks certificates.

## Getting Started

The one call most programs need is `SslCertificate::for_host`. It connects to port 443, verifies the chain and the host name against the Mozilla roots, and returns the leaf certificate.

```rust
use rupirate::ssl_certificate::SslCertificate;

let cert = SslCertificate::for_host("example.com").unwrap();

println!("valid: {}", cert.is_valid());
println!("expires in {} days", cert.days_until_expiry());
println!("issuer: {}", cert.issuer);
```

The call fails when the host is unreachable, the handshake fails, or the server presents no certificates. See [Errors](#errors) for the variants.

Fetching a certificate needs network access. If you only have certificate bytes, load them directly instead; see [Loading from a File or String](#loading-from-a-file-or-string).

## Fetching a Certificate

Fetching code lives in `src/downloader.rs`, on `SslCertificate` and `Downloader`; parsing lives in `src/certificate.rs` and host parsing in `src/host.rs`.

### Fetching by host

```rust
use rupirate::ssl_certificate::SslCertificate;

// Port 443.
let cert = SslCertificate::for_host("example.com").unwrap();

// An explicit port.
let cert = SslCertificate::for_host_port("example.com", 8443).unwrap();
```

`for_host` is shorthand for `for_host_port` with port 443. Both verify the chain and the host name. An IP address works as the host as well, and the server name check then uses the IP SANs.

A trailing dot on the host is ignored, so `example.com.` fetches the same certificate as `example.com`.

### Fetching by URL

```rust
use rupirate::ssl_certificate::SslCertificate;

let cert = SslCertificate::for_url("https://example.com:8443/some/path").unwrap();
```

`for_url` takes an `https` URL, a bare host, or a `host:port` string. Other schemes, backslashes, and port 0 are refused, because URL parsers disagree about the host in those forms. The default port is 443 when the URL has none. IPv6 addresses must be bracketed, as in `https://[::1]:8443/`.

## The Downloader Builder

`Downloader` in `src/downloader.rs` is the builder behind `SslCertificate`. You start one with `SslCertificate::download()` or `Downloader::new()`, tune it, and fetch.

```rust
use rupirate::ssl_certificate::SslCertificate;

let cert = SslCertificate::download()
    .timeout(std::time::Duration::from_secs(5))
    .for_host("example.com")
    .unwrap();
```

The defaults are a 10 second timeout, verification on, and the Mozilla roots. `Downloader` is cheap to clone, and each fetch builds its own TLS config from the current settings.

### Timeouts

```rust
use rupirate::ssl_certificate::SslCertificate;
use std::time::Duration;

let cert = SslCertificate::download()
    .timeout(Duration::from_secs(5))
    .for_host("example.com")
    .unwrap();
```

The timeout is an overall budget for DNS resolution, connecting, and the handshake together. Values under 1 ms are clamped to 1 ms, because a zero timeout cannot connect. A fetch that runs out of time surfaces as `Timeout`.

Hosts that resolve to private, loopback, link-local, or other non-public addresses are refused with `BlockedAddress` by default, so a caller-supplied host cannot reach a LAN or cloud metadata address. The check runs on the resolved addresses that are then connected to. Call `allow_private_addresses(true)` only to check internal hosts you chose yourself. `server_name` overrides the SNI and verification name, for checking a name while connecting to its IP address.

### Turning verification off

```rust
use rupirate::ssl_certificate::SslCertificate;

let cert = SslCertificate::download()
    .verify(false)
    .for_host("example.com")
    .unwrap();
```

With verification off, the handshake accepts any certificate, including expired and self-signed ones, so you can still read what the server sent.

**Warning:** Turning verification off does not make the connection trustworthy. It only lets you inspect the certificate. Never use an unverified fetch to decide that a host is safe.

`is_valid` still reports the dates honestly for an unverified certificate, so an expired certificate fetched this way reports `is_expired() == true`.

### Trusting a private CA

```rust
use rupirate::ssl_certificate::SslCertificate;

let ca_pem = std::fs::read("ca.pem").unwrap();
let cert = SslCertificate::download()
    .with_ca_pem(&ca_pem)
    .for_host("internal.example.com")
    .unwrap();
```

`with_ca_pem` trusts the PEM encoded CA certificates in the bundle instead of the Mozilla roots. `add_ca_pem` trusts a bundle in addition to the Mozilla roots, and `with_ca_file` reads the bundle from a file. `dangerously_accept_any_certificate` is the explicit spelling of `verify(false)`. Use it for internal hosts whose certificates your own CA signed. The bundle must hold at least one certificate, or the fetch fails with `InvalidPem`. The setting has no effect when verification is off.

## Downloading the Chain

```rust
use rupirate::ssl_certificate::SslCertificate;

let chain = SslCertificate::download_chain("example.com").unwrap();
let leaf = &chain[0];
println!("chain length: {}", chain.len());
```

`download_chain` returns every certificate the server presented, leaf first, in the order the server sent it. A typical public host sends the leaf plus one intermediate. `download_chain_port` takes an explicit port, and `Downloader::chain_for_host` and `chain_for_host_port` are the builder forms.

You use the chain to check that the server sends its intermediates, or to inspect an intermediate directly. The leaf in `chain[0]` is the same certificate `for_host` returns. `Downloader::chain` returns a `CertificateChain` (`leaf`, `intermediates`, `to_pem`), and `Downloader::report` returns a `FetchReport` with the negotiated TLS version, cipher suite, ALPN protocol, and peer address. No ALPN names are offered unless you call `with_alpn_protocols(&[b"h2", b"http/1.1"])`, so `alpn_protocol` stays empty by default.

## Loading from a File or String

You load a certificate without any network access when you already have the bytes. All loading code lives in `src/certificate.rs`, on `Certificate`. Inputs are capped at `MAX_CERTIFICATE_BYTES` (1 MiB) and a parser panic on hostile input becomes `InvalidCertificate`, never a crash.

### Loading from a file

```rust
use rupirate::ssl_certificate::Certificate;
use std::path::Path;

let cert = Certificate::from_file(Path::new("cert.pem")).unwrap();
assert!(cert.is_valid());
```

`from_file` accepts PEM files and raw DER files. It detects PEM by the `-----BEGIN` header and parses the first certificate in a PEM file. A missing file fails with `CannotReadFile`.

### Loading from PEM or DER

```rust
use rupirate::ssl_certificate::Certificate;

let pem = std::fs::read("cert.pem").unwrap();
let cert = Certificate::from_pem(&pem).unwrap();

// Or from a string.
let cert = Certificate::from_pem_str("-----BEGIN CERTIFICATE-----\n...").unwrap();

// Or from raw DER bytes.
let der = std::fs::read("cert.der").unwrap();
let cert = Certificate::from_der(&der).unwrap();

// Every certificate in a PEM bundle, in order.
let all = Certificate::all_from_pem(&pem).unwrap();
```

`from_pem` skips other PEM blocks, such as a private key, and parses the first certificate. `from_der` rejects trailing data after the certificate, so `valid DER plus garbage` is an error rather than a silent success.

**Note:** A certificate loaded from a file or string was never chain verified. `is_valid` checks its dates only (`is_valid_for` adds domain coverage); it says nothing about trust. See [Limitations](#limitations).

## Validity Checks

```rust
use rupirate::ssl_certificate::SslCertificate;

let cert = SslCertificate::for_host("example.com").unwrap();

assert!(cert.is_valid());
assert!(!cert.is_expired());
assert!(cert.is_valid_for("example.com"));
println!("{} days left", cert.days_until_expiry());
println!("lifespan: {} days", cert.lifespan_in_days());
```

The checks on `Certificate` are:

| Method | Meaning |
| --- | --- |
| `is_valid()` | The current time is inside the validity window. |
| `is_expired()` | The current time is past `not_after`. |
| `is_valid_for(domain)` | Valid dates and the certificate covers `domain`. |
| `days_until_expiry()` | Whole days until expiry, negative when expired. |
| `validity()` / `validity_at(ts)` | `NotYetValid`, `Valid`, or `Expired`. |
| `is_valid_at(ts)` / `days_until_expiry_at(ts)` | The same checks at a chosen moment. |
| `expires_within(window)` | Expiry is inside the window (or already past). |
| `lifespan_in_days()` | Whole days between `not_before` and `not_after`. |

`days_until_expiry` truncates toward zero, so a certificate that expired less than a day ago reports 0 days, not -1. `not_before` and `not_after` are public fields holding Unix timestamps, so you can do your own date math when you need exact seconds.

## Domain Coverage

```rust
use rupirate::ssl_certificate::SslCertificate;

let cert = SslCertificate::for_host("example.com").unwrap();

assert!(cert.matches_domain("example.com"));
assert!(cert.matches_domain("www.example.com"));
assert!(cert.applies_to_url("https://www.example.com:8443/path"));
assert_eq!(cert.domain().as_deref(), Some("example.com"));
assert!(cert.additional_domains().contains(&"www.example.com".to_string()));
```

`matches_domain` checks the SAN DNS names with `*.example.com` wildcard support. The common name is a fallback only when there are no SAN DNS names, so a CN naming another host cannot widen coverage. A wildcard matches exactly one label, so `api.wild.example.com` matches `*.wild.example.com` but `deep.api.wild.example.com` does not. Letter case and a trailing dot are ignored.

`applies_to_url` takes a full URL, a bare host, or an IP address. For an IP host it checks the IP SANs. Malformed URLs return `false` rather than an error, because this is a metadata query, not a fetch.

`domain()` returns the primary domain: the first SAN DNS name, or the common name when there are no SAN DNS names. `domain_names()` returns every covered domain, and `additional_domains()` returns all of them except the primary one.

## Certificate Details

```rust
use rupirate::ssl_certificate::SslCertificate;

let cert = SslCertificate::for_host("example.com").unwrap();

println!("subject: {}", cert.subject);
println!("issuer: {}", cert.issuer);
println!("serial: {}", cert.serial_number);
println!("signature: {}", cert.signature_algorithm);
println!("public key: {} ({} bits)", cert.public_key_algorithm, cert.public_key_size.unwrap_or(0));
println!("SHA-256: {}", cert.sha256_fingerprint);
```

The fields on `Certificate` are:

| Field | Meaning |
| --- | --- |
| `subject`, `issuer` | Distinguished names, for example `CN=example.com`. |
| `common_name`, `issuer_common_name` | Common names, when present. |
| `organization`, `subject_organization` | Issuer and subject organizations, when present. |
| `not_before`, `not_after` | Validity window as Unix timestamps. |
| `dns_names` | SAN DNS names, in certificate order. |
| `ip_addresses` | SAN IP addresses, in certificate order. |
| `serial_number` | Decimal serial number. |
| `signature_algorithm` | Signature algorithm name, or the dotted OID when unknown. |
| `public_key_algorithm` | Public key algorithm name, or `Unknown`. |
| `public_key_size` | Public key size in bits, when it could be determined. |
| `sha1_fingerprint`, `sha256_fingerprint` | Lowercase, unseparated hex digests of the DER bytes. |
| `is_pre_certificate` | The CT pre-certificate poison extension is present. |
| `is_ca` | The basic constraints mark the certificate as a CA. |
| `path_len_constraint` | Basic-constraints path length limit, when present. |
| `key_usage`, `extended_key_usage` | Usage names such as `digital_signature` and `server_auth`. |
| `subject_key_identifier`, `authority_key_identifier` | Key identifiers as hex, when present. |
| `ocsp_responders`, `ca_issuer_urls` | Authority information access URLs. |
| `crl_distribution_points` | CRL distribution point URLs. |

The helper methods are `is_self_signed()`, which compares issuer and subject distinguished names, and `uses_sha1()`, which checks the signature algorithm OID against the SHA-1 algorithms.

**Note:** `is_self_signed` is a heuristic. It compares names; it does not verify the self signature cryptographically.

`sha256_fingerprint_colon` and `sha1_fingerprint_colon` give the colon-separated uppercase form OpenSSL prints. The fingerprints are digests of the DER bytes, for display and change detection. They are not for authentication: a fingerprint tells you a certificate changed, not that it is trustworthy.

## Exporting a Certificate

```rust
use rupirate::ssl_certificate::SslCertificate;

let cert = SslCertificate::for_host("example.com").unwrap();

// Back to PEM, with 64 column base64.
let pem = cert.to_pem();
std::fs::write("example-com.pem", &pem).unwrap();

// Fields as a JSON object.
let json = cert.to_json();
let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
assert_eq!(parsed["domain"], "example.com");
```

`to_pem` wraps the DER bytes in a certificate envelope. A certificate written this way loads back with `from_pem` or `from_file` and keeps the same serial number and fingerprints.

`to_json` returns the certificate fields as a JSON object. Timestamps are Unix seconds, and the raw DER bytes are not included. The shape is Rust native, not OpenSSL's `openssl_x509_parse` shape.

## Errors

All failures are `Error` in `src/lib.rs` (`SslCertificateError` is a deprecated alias):

| Variant | When it happens |
| --- | --- |
| `InvalidHost` | The host is not a valid DNS name or IP address for TLS. |
| `InvalidUrl` | A URL passed to `for_url` has no host or a bad port. |
| `ConnectionFailed` | The TCP connection failed, timed out, or the host did not resolve. |
| `HandshakeFailed` | The TLS handshake failed, including chain verification failure. |
| `NoCertificates` | The server presented no certificates. |
| `InvalidCertificate` | DER or PEM bytes could not be parsed, or no certificate was found. |
| `InvalidPem` | PEM data or a CA bundle could not be parsed. |
| `CannotReadFile` | A certificate file could not be read. |
| `Io` | A plain I/O error. |
| `BlockedAddress` | The host resolved to a non-public address and private addresses were not allowed. |
| `Timeout` | DNS, connect, and handshake together exceeded the timeout. |
| `TooLarge` | Certificate, PEM, or file input exceeded `MAX_CERTIFICATE_BYTES`. |

Every variant implements `std::error::Error`, so you can use `?` and `.context()` style handling with it. The `ConnectionFailed` variant carries the host, the port, and the underlying I/O error as its source.

## Configuration

The crate has no environment variables, no config file, and no service provider. Everything is configured on the `Downloader`:

| Setting | Default | Meaning |
| --- | --- | --- |
| `timeout` | 10 seconds | Overall DNS + connect + handshake budget. Clamped to a minimum of 1 ms. |
| `verify` | `true` | Verify the chain and host name. `false` accepts any certificate for inspection. |
| `with_ca_pem` | Mozilla roots | Trust this PEM CA bundle instead of the Mozilla roots. |
| `add_ca_pem` | none | Trust this bundle in addition to the Mozilla roots. |
| `allow_private_addresses` | `false` | Permit private, loopback, and link-local targets. |
| `server_name` | the host | SNI and verification name override. |

## API Reference

### SslCertificate and Downloader

Fetching lives in `src/downloader.rs`.

| Call | What it does |
|---|---|
| `SslCertificate::for_host(host)` | Fetch and verify the leaf certificate on port 443. |
| `SslCertificate::for_host_port(host, port)` | The same on an explicit port. |
| `SslCertificate::for_url(url)` | Fetch from an `https` URL, a bare host, or `host:port`. |
| `SslCertificate::download_chain(host)` / `download_chain_port(host, port)` | Every presented certificate, leaf first. |
| `SslCertificate::download()` | Start a `Downloader` builder. |
| `Downloader::timeout(duration)` | Overall DNS, connect, and handshake budget. Default 10 seconds. |
| `Downloader::verify(bool)` | Chain and host name verification. Default on. |
| `Downloader::with_ca_pem(pem)` / `add_ca_pem(pem)` / `with_ca_file(path)` | Trust a private CA bundle instead of, or in addition to, the Mozilla roots. |
| `Downloader::allow_private_addresses(bool)` | Permit private, loopback, and link-local targets. Default off. |
| `Downloader::server_name(name)` | SNI and verification name override. |
| `Downloader::with_alpn_protocols(names)` | ALPN names to offer. None by default. |
| `Downloader::chain(host)` | The presented chain as a `CertificateChain`. |
| `Downloader::report(host)` | A `FetchReport`: TLS version, cipher suite, ALPN, peer address. |

### Certificate

Parsing and checks live in `src/certificate.rs`.

| Call | What it does |
|---|---|
| `Certificate::from_file(path)` | Load a PEM or DER file. |
| `Certificate::from_pem(bytes)` / `from_pem_str(text)` / `all_from_pem(bytes)` | Load from PEM. `all_from_pem` returns every certificate in a bundle. |
| `Certificate::from_der(bytes)` | Load raw DER bytes. Trailing data is an error. |
| `is_valid()` / `is_expired()` / `is_valid_for(domain)` | Date and domain checks. |
| `days_until_expiry()` / `lifespan_in_days()` / `expires_within(window)` | Expiry arithmetic. |
| `matches_domain(domain)` / `applies_to_url(url)` | Domain coverage, with wildcard and IP SAN support. |
| `domain()` / `domain_names()` / `additional_domains()` | Covered domains. |
| `to_pem()` / `to_json()` / `der()` | Export the certificate. |
| `Error` | The one error type every call returns. `MAX_CERTIFICATE_BYTES` caps input at 1 MiB. |

## Limitations

- `is_valid` checks dates only; `is_valid_for` adds domain coverage. It does not establish trust for a certificate loaded from a file or string, which was never chain verified.
- Revocation is not checked. There is no CRL or OCSP support, although the responder and CRL URLs are exposed on the certificate.
- Internationalized domain names are not converted to punycode. Pass the `xn--` form to `matches_domain` and `for_host`.
- Verification of a private CA needs `with_ca_pem`. The Mozilla roots cannot verify certificates your own CA signed.
- The API is blocking. There is no async download. Run it on a worker thread if you call it from async code.
- `is_self_signed` compares issuer and subject names. It is a heuristic, not a cryptographic self-signature check.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-ssl-certificate/LICENSE).
