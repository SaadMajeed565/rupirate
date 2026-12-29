# Changelog

## 0.3.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.
- **Breaking:** `AuthenticationResults::all_passed()` now requires a DMARC pass (the only verdict that aligns the visible `From` domain) with no reported SPF/DKIM failure. SPF or DKIM passing alone no longer counts.

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.1.0

- Initial release: Mailgun, Postmark, SendGrid, Amazon SES (through SNS), and Resend as feature-gated drivers of one package, behind one routing API (`Mailbox`, `InboundEmail`, `Attachment`).
- Provider verification fail-closed before parsing: Mailgun and Resend HMAC signatures with freshness windows, Postmark and SendGrid basic-auth credentials (SendGrid optionally ECDSA-signed), SES SNS RSA signatures with a host-validated, cached certificate fetch and optional topic pinning. Empty secrets are refused at construction.
- Routing by recipient, sender, or subject with a fallback; deduplication on the provider delivery id with a bounded in-memory store and a `DedupStore` trait for database-backed stores.
- Shared size limits for payloads, bodies, and attachments; attachment filenames sanitized against traversal, saving refuses to overwrite; SPF, DKIM, and DMARC verdicts carried where providers report them.
- Request-based receiving: `Mailbox::receive_request(&driver, &mut request)` receives a JSON or form-encoded delivery straight from the framework request, reading the exact raw body and every header internally; `WebhookRequest::from_request` builds the delivery without receiving it. Multipart deliveries (Mailgun, SendGrid) are refused there, because the framework does not keep the raw multipart body; they keep going through `Mailbox::receive` with a `WebhookRequest::form`. The raw and form constructors keep working unchanged.
