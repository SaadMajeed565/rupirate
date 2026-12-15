# Changelog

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
