# Changelog

## 0.3.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.1.0

- First release: FCM (HTTP v1, service-account OAuth2), APNs (token-based ES256, HTTP/2, sandbox and production), and Web Push (VAPID, RFC 8291 encrypted payloads) as feature-gated drivers of one package, with a provider-neutral message and target model, a framework notification channel with queued delivery, subscription management with dead-target pruning, per-provider payload caps, and recording fakes for tests. Credentials fail closed and stay out of errors and `Debug` output; Web Push endpoints are validated as an SSRF surface with an optional allowed-hosts list.
