# Changelog

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-smtp` will be documented in this file.

## 0.1.0 — 2026-12-15

- First release. SMTP transport for the framework mail system through its driver extension point: the provider adds an `smtp` mailer and reads the Laravel PHP `MAIL_*` variables, so `MAIL_MAILER=smtp` is the whole setup.
- STARTTLS and implicit TLS with certificate verification (Mozilla roots, custom CA, or explicitly off for local servers); TLS is required, never downgraded, and plaintext credentials to a non-loopback host are refused without an explicit opt-in.
- AUTH PLAIN, LOGIN, CRAM-MD5, and XOAUTH2; connection reuse with `RSET` validation and duplicate-safe reconnect; blind copies in the envelope only; one rejected recipient aborts the message.
- `SmtpSettings` per mailer for a second server, `SmtpError` with stage/code/transience and password-scrubbed messages, raw-MIME sending, and a recording `SmtpFake` for tests.
