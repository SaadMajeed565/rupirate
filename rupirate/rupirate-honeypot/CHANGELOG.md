# Changelog

All notable changes to `rupirate-honeypot` will be documented in this file.

## 0.2.1 — 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in the README and DOCUMENTATION.md are now absolute GitHub URLs, so they work from crates.io. No code changes.

## 0.2.0 — 2026-12-09

- Moved to laravel-rust 0.3 (sqlx removed, unified database API).

## 0.1.3 — 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::honeypot::`) and the docs recommend the facade. No code changes.

## 0.1.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install first, matching the README. No code changes.

## 0.1.1 — 2026-12-08

- Docs only: README now shows the facade install instructions (`cargo add rupirate --features honeypot`). No code changes.

## 0.1.0 — 2026-12-08

- First release. Full port of `spatie/laravel-honeypot`: randomized honeypot field names, signed time token with minimum and maximum age, per-form scopes, spam responders (blank page, reject, redirect back), `SpamDetectedEvent`, a validation rule, and a MiniJinja `honeypot_fields()` helper.
- Env names follow upstream (`HONEYPOT_NAME`, `HONEYPOT_SECONDS`, `HONEYPOT_VALID_FROM`); the pre-release names `HONEYPOT_FIELD` and `HONEYPOT_MIN_SECONDS` are renamed. Minimum age default is `1` second, matching upstream.
