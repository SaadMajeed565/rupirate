# rupirate-smtp — Completion Report

**Date:** 2026-12-15 · **Version:** 0.1.0 (not published, not pushed, per instructions)
**Necessity:** framework mail ships Resend/SES/log/failover only; grep `smtp` over
installed laravel-rust 0.3.0 = 1 hit (a doc comment in
`laravel-rust-notifications/src/mail/email.rs:198` anticipating SMTP transports).

## Framework integration (verified against installed 0.3.0 source)

The framework **does** have a driver extension point, so nothing fights it:

- `laravel::mail::Transport` trait (`laravel-rust-notifications-0.3.0/src/mail/transport.rs`)
  — implement `send(&Email) -> Result<SentMessage>`.
- `Drivers::extend(name, factory)` + `Registrar::mail()` — register a named driver;
  the factory receives the container and the `MailerDefinition`, whose
  `settings::<T>()` reads per-mailer settings from `CustomMailer::settings`.
- `Email::to_mime()` renders RFC 5322 MIME with no `Bcc` header, explicitly
  "for transports that send raw MIME, such as SMTP"; envelope recipients come
  from `to()/cc()/bcc()`.
- Provider `config` hook runs before application config, so the provider adds a
  default `smtp` mailer that application config can replace; `boot` validates
  settings when the default mailer is SMTP.

## Concept classes / API shape

One concept per type, no god-class:

- `SmtpServiceProvider` — thin wiring (config discovery, default mailer, driver, boot validation).
- `SmtpConfig` — `Section` from `MAIL_*` env (Laravel PHP names) + `MAIL_SMTP_*` additions; no `Debug` (holds password).
- `SmtpSettings` — per-mailer server settings builder; parts: `TlsMode`, `AuthMechanism`, `Credentials` (redacted `Debug`).
- `SmtpMailer` — registration helpers: `DRIVER = "smtp"`, `config(settings) -> CustomMailer`, `register(&mut Registrar)`.
- `SmtpTransport` — `Transport` impl + `send_raw(envelope, mime)` + `close()`.
- `Envelope` — from/recipients (bcc included, deduped, injection-checked), `MAX_RECIPIENTS`.
- `SmtpError` + `Stage` — code, stage, transient/permanent, `may_have_delivered()`, status 503/502 via `into_laravel_error()`.
- `SmtpFake` + `RecordedMessage` — recording transport for tests.
- Protocol engine is private (`src/client.rs`), framework-free apart from settings/error types.

## Features vs upstream (Laravel PHP / Symfony Mailer SMTP)

Parity: STARTTLS (`tls`) and implicit TLS (`ssl`) with conventional ports,
AUTH PLAIN/LOGIN/CRAM-MD5/XOAUTH2 (auto or pinned), EHLO domain, timeouts,
SIZE limit handling, 8BITMIME, queue-id extraction, named mailers, failover
compatibility (ordinary framework mailer), queued mail, per-mailer settings.
Stronger than upstream defaults: TLS required never downgraded (missing
STARTTLS fails closed), plaintext credentials to non-loopback refused without
explicit opt-in, credentials scrubbed from error text even if the server
echoes them (incl. base64 forms), reply line/count caps, one rejected
recipient aborts the whole message (no silent partial delivery), connection
reuse with RSET validation and duplicate-safe reconnect (never retries after
the DATA terminator), boot-time validation of the default SMTP mailer.
Adapted/blocked: no mTLS client certificates, no DSN requests, ASCII envelope
addresses only (framework punycodes domains; SMTPUTF8 not requested), one
pooled connection per mailer (concurrent sends open extra connections),
1000-recipient cap. Documented in README/DOCUMENTATION Limitations.

Protocol is implemented in-crate (tokio + tokio-rustls/ring + webpki-roots +
base64 + hmac/md-5) rather than via lettre, so the no-credential-leak and
fail-closed-TLS guarantees hold by construction and errors carry stage/code.
New deps are all maintained and already in the workspace tree except
tokio-rustls/webpki-roots/md-5 (webpki-roots already used by
rupirate-ssl-certificate). `cargo audit` on the isolated tree: 364 deps, no
vulnerabilities.

## Tests

36 tests, all passing, against a scriptable fake SMTP server with real TLS
(test CA + localhost cert fixtures): 11 unit, 13 package, 12 redteam.
Hostile coverage: STARTTLS stripping (downgrade) with no AUTH/MAIL sent,
credentials without AUTH extension, server echoing password + base64 into
errors, malformed/endless/silent greetings, greeting refusal codes, oversized
message vs server SIZE and configured cap, injection via host/credentials/
EHLO/envelope, plaintext-credential refusal, transient vs permanent marking.
Package coverage: plain/STARTTLS/implicit-TLS sends, all AUTH mechanisms,
reuse + RSET + stale-connection reconnect without duplication, reuse off,
wrong password, unverified cert refused, rejected recipient abort,
dot-stuffing, framework mail end-to-end (MAIL_MAILER=smtp, bcc in envelope
only, queue id), named-mailer settings shape.
Clippy `--all-targets` clean, `cargo fmt --check` clean,
`cargo publish --dry-run` passes (17 files, 53.7KiB compressed).

Verification ran in an isolated copy with its own target dir because the
shared workspace target lock was saturated by parallel builders and, at the
start, workspace resolution was broken by a concurrent permission version
bump (facade `^0.4` vs permission 0.5.0; since fixed upstream). The crate is a
workspace member; a workspace-level `cargo test -p rupirate-smtp` still needs
one run by the coordinator, and Cargo.lock was left alone (it will gain the
new member/deps on first workspace build).

## Docs

README (110 lines) + DOCUMENTATION.md per two-file spec, facade-first install
(`features = ["smtp"]`), facade-path examples, absolute GitHub blob URLs,
CHANGELOG 0.1.0. Design defaults are mine: fail-closed TLS, abort-on-any-
rejected-recipient, 32MiB cap, 30s timeout, reuse on.

## Facade wiring needed (coordinator)

- `rupirate/Cargo.toml`: `rupirate-smtp = { version = "0.1", path = "../rupirate-smtp", optional = true }`
- feature: `smtp = ["dep:rupirate-smtp"]`
- `rupirate/src/lib.rs`: `#[cfg(feature = "smtp")] pub use rupirate_smtp as smtp;`

## Caveats

Never run in a real application or against a real provider; tested only
against the fake server. Audit and hardening were my own, not independent.
XOAUTH2 tested against the fake's Google-style challenge, not Google.
Test TLS fixtures expire in 2035.
