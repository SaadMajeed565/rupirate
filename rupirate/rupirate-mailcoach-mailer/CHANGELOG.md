# Changelog

All notable changes to `rupirate-mailcoach-mailer` will be documented in this file.

## 0.2.1 — 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in README.md and DOCUMENTATION.md are now absolute GitHub URLs so they work from crates.io.

## 0.2.0 — 2026-12-09

- Moved to laravel-rust 0.3 (sqlx removed, unified database API).

## 0.1.3 — 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::mailcoach_mailer::`) and the docs recommend the facade. No code changes.

## 0.1.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install first, matching the README. No code changes.

## 0.1.1 — 2026-12-08

- Docs only: README now shows the facade install instructions (`cargo add rupirate --features mailcoach-mailer`). No code changes.

## 0.1.0 — 2026-12-08

- Initial release. Mailcoach mail transport for Laravel Rust: saved templates with replacements, attachments (bytes, files, storage, URLs) with a combined 25 MiB limit and inline images, readable API failures, 30-second timeout with no redirects, and the `mailcoach-mailer:send-test` command.
