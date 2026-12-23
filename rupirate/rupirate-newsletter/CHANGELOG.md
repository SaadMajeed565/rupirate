# Changelog

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.1.0

- Initial release: Mailchimp, MailerLite, Brevo, and Mailcoach as feature-gated drivers of one package, behind one subscription API (`Newsletter`, `Lists`, `Subscribers`, `SubscribeOptions`).
- Subscribe with double opt-in, unsubscribe (idempotent, never a delete), get, tags, erasure delete, and list discovery. Unsupported provider features fail closed with a typed error instead of being silently dropped.
- API keys travel in headers only and never appear in errors, logs, or `Debug` output; provider error bodies are never echoed. Fixed endpoints, no redirects, size-capped responses, validated self-hosted Mailcoach endpoint.
- A recording `NewsletterFake` transport for tests.
