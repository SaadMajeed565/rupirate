# Changelog

## 0.3.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-comments` will be documented in this file.

## 0.1.0 - 2026-12-15

- First release. Polymorphic comments for Laravel Rust in the shape of `spatie/laravel-comments`, rebuilt headless: threaded replies with a depth cap, a moderation state machine (`pending`, `approved`, `rejected`, `spam`) with a pending queue, toggle reactions with per-author caps, a spam/rate gate hook, an edit/delete policy hook with an owner-only default, guest comments behind a config switch, and soft delete with moderator restore and hard purge. Bodies are stored raw and escaped on render with `body_html`. No bundled routes or components; the application owns its endpoints and authorization.
