# Changelog

All notable changes to `rupirate-ssl-certificate` will be documented in this file.

## [0.1.0] - 2026-12-08

- Initial release. Fetch and validate SSL certificates: leaf and full-chain
  download by host, port, or URL, with chain verification against the
  Mozilla roots, configurable timeout, verification off for inspecting
  expired or self-signed certificates, and custom CA bundles for private
  CAs. Load certificates from a file (PEM or DER), a PEM string, or raw
  DER bytes. Validity, expiry, lifespan, and wildcard domain checks, plus
  serial number, fingerprints, signature and public key details,
  organizations, SAN DNS names and IP addresses, and PEM/JSON export.
