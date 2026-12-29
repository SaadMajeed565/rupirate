# Changelog

## 0.3.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.
- Framework mail queue retries (`MAIL_TRIES`/`MAIL_BACKOFF`) arrived in Laravel Rust 0.6; check queued-mail retry settings.

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-smtp` will be documented in this file.

## 0.1.0 — 2026-12-15

- First release. SMTP transport for the framework mail system through its driver extension point: the provider adds an `smtp` mailer and reads the Laravel PHP `MAIL_*` variables, so `MAIL_MAILER=smtp` is the whole setup.
- STARTTLS and implicit TLS with certificate verification (Mozilla roots, custom CA, or explicitly off for local servers); TLS is required, never downgraded, and plaintext credentials to a non-loopback host are refused without an explicit opt-in.
- AUTH PLAIN, LOGIN, CRAM-MD5, and XOAUTH2; connection reuse with `RSET` validation and duplicate-safe reconnect; blind copies in the envelope only; one rejected recipient aborts the message.
- `SmtpSettings` per mailer for a second server, `SmtpError` with stage/code/transience and password-scrubbed messages, raw-MIME sending, and a recording `SmtpFake` for tests.
