# Changelog

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.1.0

- First release: FCM (HTTP v1, service-account OAuth2), APNs (token-based ES256, HTTP/2, sandbox and production), and Web Push (VAPID, RFC 8291 encrypted payloads) as feature-gated drivers of one package, with a provider-neutral message and target model, a framework notification channel with queued delivery, subscription management with dead-target pruning, per-provider payload caps, and recording fakes for tests. Credentials fail closed and stay out of errors and `Debug` output; Web Push endpoints are validated as an SSRF surface with an optional allowed-hosts list.
