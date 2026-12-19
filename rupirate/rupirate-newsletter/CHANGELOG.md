# Changelog

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.1.0

- Initial release: Mailchimp, MailerLite, Brevo, and Mailcoach as feature-gated drivers of one package, behind one subscription API (`Newsletter`, `Lists`, `Subscribers`, `SubscribeOptions`).
- Subscribe with double opt-in, unsubscribe (idempotent, never a delete), get, tags, erasure delete, and list discovery. Unsupported provider features fail closed with a typed error instead of being silently dropped.
- API keys travel in headers only and never appear in errors, logs, or `Debug` output; provider error bodies are never echoed. Fixed endpoints, no redirects, size-capped responses, validated self-hosted Mailcoach endpoint.
- A recording `NewsletterFake` transport for tests.
