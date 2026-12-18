# rupirate-ssl-certificate Phase A quality sweep (2026-12-15)

Crate: `rupirate-ssl-certificate` 0.1.5 to **0.2.0** (local only).
Facade constraint moved `0.1` to `0.2`.

## DX / API

Before: one 1168-line `src/lib.rs`; `SslCertificateError` as the
only error name; validity only as booleans against now; chain as a
bare vector; CA bundle replace-only; no SNI override.

After: `certificate.rs` / `downloader.rs` / `host.rs`; canonical
`Error` (old name deprecated); `Validity`, `validity_at`,
`is_valid_at`, `days_until_expiry_at`, `expires_within`;
`CertificateChain` and `FetchReport` (TLS version, cipher, ALPN,
peer address); key/extended-key usage, path length, key
identifiers, OCSP/CA-issuer/CRL URLs; colon fingerprints;
`add_ca_pem`, `with_ca_file`, `server_name`,
`dangerously_accept_any_certificate`.

## Defects fixed (hostile pass)

1. **SSRF via host parameter.** Any host, including loopback, LAN,
   and 169.254.169.254, was connected to. Non-public resolved
   addresses are refused by default (`BlockedAddress`), judged on
   the addresses actually connected to, IPv4-mapped forms
   included; `allow_private_addresses(true)` opts in for internal
   hosts.
2. **Timeout did not bound DNS or the whole fetch.** Resolution
   was unbounded and each read reset the clock. The timeout is now
   an overall DNS + connect + handshake budget (`Timeout`).
3. **URL confusion.** Non-https schemes were ignored and
   backslash forms disagreed with browsers about the host; both
   are refused, as is port 0.
4. **Unbounded, panic-prone parsing.** DER/PEM/file inputs are
   capped at 1 MiB (`TooLarge`, bounded file reads) and parser
   panics become `InvalidCertificate`.
5. **CN widened coverage.** With SANs present, a common name
   naming another host still matched. CN is now fallback-only.

## Features added / blocked

Added above. Blocked, documented: revocation checking (no
OCSP/CRL client; responder URLs are exposed), IDNA conversion
(pass punycode), async download.

## Evidence

32 tests passed, 1 ignored live-network test (15 unit, 11 cert incl. local openssl servers, 5 phase_a, 1 doc), verified in an isolated copy of the four crates with a private target (`cargo test --offline -j 2`); no live public fetch was run.

## Caveats

Never run in a real app; audit was the author's own. Local and
internal hosts now need `allow_private_addresses(true)`. Live
public fetch remains an ignored test; local openssl server tests
cover verified, unverified, private-CA, and chain paths.

## Second pass (sweep F2 verification)

The first pass died before verification and left the crate not
compiling (duplicate `Error` alias, private `parse_host_port`,
private `parsed_extension` field). Fixed, plus: NAT64/6to4/
IPv4-compatible SSRF spellings blocked, saturating expiry math,
empty DNS labels never match, `add_ca_pem` accumulates, CA bundle
size cap, `with_alpn_protocols`, control stripping in display
fields, first-certificate PEM parsing stops at the first cert,
OpenSSL text-dump files load. Framework overlap: no certificate
inspection in installed laravel-rust 0.3.
