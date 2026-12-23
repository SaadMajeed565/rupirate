# Changelog

## 0.3.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.

## 0.2.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.2.0 — 2026-12-15

- Phase A quality sweep. Split into `certificate.rs`, `downloader.rs`, and `host.rs`. New `Validity`, `CertificateChain`, `FetchReport` (TLS version, cipher, ALPN, peer address), key/extended-key usage, path length, key identifiers, OCSP/CA-issuer/CRL URLs, colon fingerprints, validity-at/expires-within checks, `add_ca_pem`, `with_ca_file`, `server_name`, and `dangerously_accept_any_certificate`. `Error` is the canonical error name; `SslCertificateError` is deprecated.
- Hostile fixes: SSRF guard refuses private/loopback/link-local/metadata addresses by default (`allow_private_addresses(true)` opts in, checked on the resolved addresses); the timeout is an overall DNS + connect + handshake budget returning `Timeout`; non-https schemes, backslash host confusion, and port 0 are refused; certificate/PEM/file inputs are capped at 1 MiB and parser panics become errors; the common name no longer widens coverage when SANs exist.
- Follow-up hardening in the same sweep: the crate compiles again after the split (deprecated alias is `SslCertificateError`), NAT64/6to4/IPv4-compatible spellings of private addresses hit the SSRF guard, expiry math saturates, empty DNS labels never match, `add_ca_pem` accumulates bundles, CA bundles are size-capped, `with_alpn_protocols` offers ALPN names, and control characters are stripped from distinguished-name display fields. Finisher pass: connect attempts are capped at 16 resolved addresses inside one overall connect budget, so a name resolving to many dead addresses cannot keep the detached fetch worker connecting past the timeout.

## 0.1.5 — 2026-12-09

- Docs only: README.md and DOCUMENTATION.md links to DOCUMENTATION.md and LICENSE now use absolute GitHub URLs, so they work from crates.io. No code changes.

## 0.1.4 — 2026-12-09

- Docs only: the install docs now point at the rupirate facade 0.3 (laravel-rust 0.3 line); the direct-install snippet now says 0.1.4. No code changes.

## 0.1.3 — 2026-12-08

- Docs only: all code examples now use the facade paths (`rupirate::ssl_certificate::`); the import-path note now says direct installs use `rupirate_ssl_certificate::`.

All notable changes to `rupirate-ssl-certificate` will be documented in this file.

## [0.1.2] - 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install instructions first, with the direct install as the alternative.

## [0.1.1] - 2026-12-08

- Docs only: README now shows the facade install instructions.

## [0.1.0] - 2026-12-08

- Initial release. Fetch and validate SSL certificates: leaf and full-chain
  download by host, port, or URL, with chain verification against the
  Mozilla roots, configurable timeout, verification off for inspecting
  expired or self-signed certificates, and custom CA bundles for private
  CAs. Load certificates from a file (PEM or DER), a PEM string, or raw
  DER bytes. Validity, expiry, lifespan, and wildcard domain checks, plus
  serial number, fingerprints, signature and public key details,
  organizations, SAN DNS names and IP addresses, and PEM/JSON export.
