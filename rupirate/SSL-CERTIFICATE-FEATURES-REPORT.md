# rupirate-ssl-certificate — features report

Upstream: Spatie `spatie/ssl-certificate` (PHP/OpenSSL) and Spatie's own Rust
port `spatie-ssl-certificate` 1.1.0 (public API surface used as the parity
checklist; implementation here is original). Baseline before this loop:
`src/lib.rs` (~250 lines), `tests/cert.rs` (2 tests), 6 unit tests + 1
ignored live test, README 40 lines, no `DOCUMENTATION.md`.

## Baseline verdict

- Rich featured: NO. Leaf-only fetch, no file/PEM loading, no chain, no
  verify toggle, no custom CA, no timeout control, no URL input, and most
  of the upstream metadata surface missing.
- Production ready: NO. Two live bugs (trailing DER data accepted, TCP
  connect with no timeout) and no local-server fetch test at all.
- Clean docs: NO. README is 40 lines and off-spec; no DOCUMENTATION.md.

## Gaps found (missing features vs upstream)

1. Load from file (PEM or DER) — upstream `createFromFile`.
2. Load from a PEM string — upstream `createFromString`.
3. Load from a URL (`https://host:port/path`) — upstream accepts a URL.
4. Chain download — upstream Rust port downloads the full presented chain.
5. Verify toggle — PHP `createForHostName($host, $port, $verifyCertificate)`;
   downloading an expired or self-signed certificate was impossible.
6. Custom CA bundle (PEM) — needed for private/internal CAs and for any
   local verified fetch test.
7. Configurable timeout — connect, read and write were hardcoded to 10 s,
   and the TCP connect itself had no timeout at all.
8. Metadata: serial number, SHA-1/SHA-256 fingerprints, signature
   algorithm, public key algorithm and size, issuer common name,
   issuer/subject organization, IP SANs, `is_self_signed`,
   `uses_sha1`, `lifespan_in_days`, `domain()` / `additional_domains()`,
   `is_ca`, pre-certificate flag.
9. `to_pem()` / `to_json()` — upstream `toArray` round-trip.
10. Combined validity check `is_valid_for(domain)` and `applies_to_url(url)`
    — upstream `isValid($domain)` / `appliesToUrl`.
11. IP-address hosts and wildcard/IP SAN matching.

## Issues found (proven live or by reading the code)

- **F1 — trailing DER data accepted.** `Certificate::from_der` ignored the
  remainder returned by `X509Certificate::from_der`, so `valid-der +
  garbage` parsed successfully. Proven with a throwaway test.
- **F2 — TCP connect has no timeout.** `TcpStream::connect` was used
  directly, so a black-holed host blocks until the OS gives up (minutes),
  despite the 10 s read/write timeouts. Proven by reading the code.
- **F3 — CN silently lost for non-UTF-8 string types.** `common_name` used
  `String::from_utf8` on the raw value bytes, so a TeletexString CN came
  back as `None`. Fixed with `as_str()` plus a lossy fallback.
- **F4 — trailing-dot domains never match.** `matches_domain("example.com.")`
  returned false. Fixed by trimming a trailing dot on both sides.
- **F5 — `days_until_expiry` truncates toward zero for expired certs**
  (expired 1 hour ago reports 0 days, not -1). Kept, documented: matches
  the upstream Rust port's truncation.
- **F6 — docs stale for publish.** README said "Not on crates.io yet" with
  a path-only install snippet, and the lib.rs doc example was commented
  out. Rewritten to the two-file spec for 0.1.0.

## What was built (this loop)

- `Certificate::from_der` (now rejects trailing data), `from_pem`,
  `all_from_pem`, `from_pem_str`, `from_file` (PEM or DER auto-detected).
- `Certificate::to_pem`, `to_json`.
- Full metadata fields: `serial_number`, `signature_algorithm`,
  `public_key_algorithm`, `public_key_size`, `issuer_common_name`,
  `organization`, `subject_organization`, `ip_addresses`,
  `sha1_fingerprint`, `sha256_fingerprint`, `is_pre_certificate`.
- Methods: `domain()`, `additional_domains()`, `domain_names()`,
  `lifespan_in_days()`, `is_self_signed()`, `uses_sha1()`, `is_ca()`,
  `is_valid_for(domain)`, `applies_to_url(url)`.
- `Downloader` builder: `timeout()`, `verify(bool)`, `with_ca_pem()`,
  `for_host`, `for_host_port`, `for_url`, `chain_for_host`,
  `chain_for_host_port`. `SslCertificate::for_host` / `for_host_port` /
  `for_url` / `download_chain` delegate to it with the old defaults.
- Accept-all verifier (own implementation of rustls
  `ServerCertVerifier`) used only when `verify(false)` is set; it is
  documented as insecure and never the default.
- Connect timeout via DNS resolution + `TcpStream::connect_timeout`;
  timeout clamped to a minimum of 1 ms (a zero timeout is rejected
  silently-clamped, documented as a design default).
- Local TLS server tests with `openssl s_server`: verified fetch with a
  private CA, unverified fetch of a self-signed cert, default verification
  rejecting the self-signed cert, and a 2-certificate chain download.
- Docs rewritten to the two-file spec (README short, DOCUMENTATION.md
  full guide) for 0.1.0.

## Loop findings fixed during the build

- **Serial number was colon-separated hex, not decimal.** The first
  build used `raw_serial_as_string()`, whose doc line says "separated
  by ':'". The upstream value is decimal, so the build now uses the
  parsed `BigUint` serial. Proven by a failing test assertion.
- **`openssl req -x509` marks the cert a CA by default.** The unit-test
  fixture reported `is_ca == true` until the generator pinned
  `basicConstraints=critical,CA:FALSE` for plain certs. The `is_ca`
  implementation was correct; the fixture was wrong.
- **Parallel tests shared one temp directory per PID** and overwrote
  each other's certificate files, causing a flaky failure. Both test
  helpers now use a per-call unique directory.
- **A 1 ms timeout is racy under load.** The zero-timeout test accepts
  a valid certificate, `ConnectionFailed`, or `HandshakeFailed`, and
  asserts only that the call returns promptly without panicking.

## Final verification (this loop)

- Tests: 27 passed, 0 failed, 1 ignored (live `example.com` fetch,
  needs internet). Baseline was 9 passed. Five consecutive full runs
  green. Tests run against local fixtures only, except the ignored one.
- Clippy: 0 warnings (`--all-targets`). `cargo fmt --check`: clean.
- `cargo publish --dry-run`: passes, 9 files packaged.
- Testbed `cargo check`: builds.
- New dependencies, all already in the workspace lock: `sha1`,
  `sha2`, `base64`, `serde_json`.

## Deliberately not built

- CRL / OCSP revocation checking. Upstream PHP does not do it either
  (the liquidweb fork does); rustls exposes no revocation API and
  fetching CRLs is out of scope for this crate.
- Trust verification for certificates loaded from a file or string.
  `is_valid` checks dates and domain coverage only; a loaded file was
  never chain-verified, exactly as upstream documents.
- `peer_address` on a download result. The upstream Rust port exposes it;
  this crate returns the certificate(s) only. Noted here so the user can
  ask for it.
- Async API. The crate is blocking by design, like the rest of the
  workspace's sync surface.
- A Laravel service provider / config. The crate is framework-agnostic
  plain Rust, like `rupirate-pdf-to-text`; there is nothing to configure
  in the framework.
