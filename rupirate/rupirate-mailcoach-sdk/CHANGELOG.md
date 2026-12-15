# Changelog

All notable changes to `rupirate-mailcoach-sdk` will be documented in this file.

## 0.2.1 — 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in README.md and DOCUMENTATION.md are now absolute GitHub URLs so they work from crates.io.

## 0.2.0 — 2026-12-09

- Move to laravel-rust 0.3: sqlx removed, unified database API (framework pin only).

## 0.1.3 — 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::mailcoach_sdk::`) and the docs recommend the facade. No code changes.

## 0.1.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install first, matching the README. No code changes.

## 0.1.1 — 2026-12-08

- Docs only: README now shows the facade install instructions (`cargo add rupirate --features mailcoach-sdk`). No code changes.

## 0.1.0 — 2026-12-08

- Initial release. Full Mailcoach API client: email lists, list tags, subscribers, campaigns, campaign statistics, templates, automation mails, automations, and transactional mail, with typed errors, list options, pagination, custom endpoints, and a 30-second timeout.
