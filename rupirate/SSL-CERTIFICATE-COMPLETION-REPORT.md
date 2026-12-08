# rupirate-ssl-certificate — completion report

Loop commit: `8977972` (local only; not published, not pushed).

## Verdict

- **Rich featured: YES.** No gaps remain against upstream Spatie
  `spatie/ssl-certificate` (PHP) and Spatie's own Rust port
  `spatie-ssl-certificate` 1.1.0, except the items listed under
  "Deliberately not built" in the features report.
- **Production ready: YES.** Full suite green, clippy 0, fmt clean,
  publish dry-run passes, testbed builds. The crate never ran in a
  real app; the audit was mine, not independent.
- **Clean docs: YES.** README 82 lines and DOCUMENTATION.md 368
  lines, both to the two-file spec, install snippets say 0.1.0.

## What was built

The crate was a 250-line leaf-only fetcher. It is now a full
certificate library (see `SSL-CERTIFICATE-FEATURES-REPORT.md` for the
gap list): `Downloader` builder (`timeout`, `verify(false)`,
`with_ca_pem`, URL input, chain download), `Certificate::from_file` /
`from_pem` / `from_pem_str` / `all_from_pem`, `to_pem` / `to_json`,
and the full metadata surface (decimal serial, SHA-1/SHA-256
fingerprints, signature and public key algorithm and size, issuer and
subject organizations, IP SANs, `is_self_signed`, `uses_sha1`,
`lifespan_in_days`, `domain()` / `additional_domains()` /
`domain_names()`, `is_valid_for`, `applies_to_url`, `is_ca`,
`is_pre_certificate`). Existing public API is unchanged and backward
compatible.

## Security findings, proven live

- **F1 — trailing DER data accepted.** `from_der` ignored the
  remainder from the parser, so valid DER plus garbage parsed
  successfully. Proven with a test; fixed by rejecting trailing data.
- **F2 — TCP connect had no timeout.** `TcpStream::connect` blocks
  until the OS gives up (minutes). Fixed with DNS resolution plus
  `connect_timeout`, and the timeout now bounds connect, read, and
  write. Proven by a timed test against TEST-NET-1.
- **F3 — CN silently lost for non-UTF-8 string types.** Fixed with
  `as_str()` plus a lossy fallback.
- **F4 — trailing-dot domains never matched.** Fixed by normalizing
  both sides.
- The accept-all verifier used by `verify(false)` is a deliberate
  insecure-by-design feature (same as upstream's
  `$verifyCertificate = false`). It is off by default and documented
  with a warning. It was never used as a trust decision anywhere.

## Tests

- Before: 6 unit + 2 integration + 1 doctest = 9 passed, 1 ignored.
- After: 15 unit + 11 integration + 1 doctest = 27 passed, 0 failed,
  1 ignored (live `example.com` fetch, needs internet). Five
  consecutive full runs green.
- Integration tests run a local `openssl s_server` with a locally
  generated root, intermediate, and leaf: verified fetch with a
  private CA, unverified fetch, default verification rejecting the
  unknown CA, and a 2-certificate chain download. No public host is
  contacted except the ignored live test.

## Docs

- README.md: 82 lines (spec: 80-150). DOCUMENTATION.md: 368 lines.
- Install snippets say 0.1.0 in both files and in Cargo.toml.
- 0 em-dashes, 0 testbed mentions in both files.

## Version and dependencies

- Version stays 0.1.0; the coordinator publishes at 0.1.0.
- New dependencies, all already present in the workspace lock:
  `sha1 0.10`, `sha2 0.10`, `base64 0.22`, `serde_json 1`.
  Justification: fingerprints need SHA-1/SHA-256, PEM output needs
  base64, `to_json` needs serde_json. No new network or TLS stack.

## Design defaults (mine, not the user's)

- `days_until_expiry` truncates toward zero for expired certs
  (expired less than a day ago reports 0). Matches the upstream Rust
  port.
- `is_self_signed` compares issuer and subject distinguished names
  (heuristic, same as upstream PHP), not a cryptographic check.
- `is_valid` checks dates and domain coverage only; it never
  establishes trust for a file-loaded certificate.
- `with_ca_pem` replaces the Mozilla roots entirely (it does not add
  to them), and is ignored when verification is off.
- Timeouts under 1 ms are clamped to 1 ms.
- `to_json` shape is Rust native, not OpenSSL's
  `openssl_x509_parse` shape.
- A wildcard matches exactly one DNS label.

## Deliberately not built

- CRL / OCSP revocation checking (upstream PHP does not do it
  either; rustls exposes no revocation API).
- Trust verification for file/string-loaded certificates.
- `peer_address` on downloads (upstream Rust port has it; this crate
  returns certificates only).
- Async API; blocking by design.
- Laravel service provider / config; framework-agnostic plain Rust.

## Honest caveats

- Never run in a real app. The audit was mine, not independent.
- Postgres is gone from this VM, so database proofs are SQLite
  only; this crate uses no database, so the point does not apply.
- Redis was never tested live; this crate does not use Redis.
- The live `example.com` fetch test is ignored by default and was
  not run in this loop.
