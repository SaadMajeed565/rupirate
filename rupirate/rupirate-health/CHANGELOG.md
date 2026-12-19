# Changelog

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.1.0

- First release. Pluggable health checks (database, cache, queue, disk, environment, HTTP, heartbeat, custom) with per-check timeouts, concurrent runs, single-flight report caching, stored result history, transition-based alerting, and an endpoint that answers statuses to everyone and details only to token holders. HTTP probes are allowlisted with no redirects and no private IP literals by default.
