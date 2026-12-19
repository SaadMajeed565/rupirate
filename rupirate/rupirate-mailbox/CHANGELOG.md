# Changelog

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.1.0

- Initial release: Mailgun, Postmark, SendGrid, Amazon SES (through SNS), and Resend as feature-gated drivers of one package, behind one routing API (`Mailbox`, `InboundEmail`, `Attachment`).
- Provider verification fail-closed before parsing: Mailgun and Resend HMAC signatures with freshness windows, Postmark and SendGrid basic-auth credentials (SendGrid optionally ECDSA-signed), SES SNS RSA signatures with a host-validated, cached certificate fetch and optional topic pinning. Empty secrets are refused at construction.
- Routing by recipient, sender, or subject with a fallback; deduplication on the provider delivery id with a bounded in-memory store and a `DedupStore` trait for database-backed stores.
- Shared size limits for payloads, bodies, and attachments; attachment filenames sanitized against traversal, saving refuses to overwrite; SPF, DKIM, and DMARC verdicts carried where providers report them.
- Request-based receiving: `Mailbox::receive_request(&driver, &mut request)` receives a JSON or form-encoded delivery straight from the framework request, reading the exact raw body and every header internally; `WebhookRequest::from_request` builds the delivery without receiving it. Multipart deliveries (Mailgun, SendGrid) are refused there, because the framework does not keep the raw multipart body; they keep going through `Mailbox::receive` with a `WebhookRequest::form`. The raw and form constructors keep working unchanged.
