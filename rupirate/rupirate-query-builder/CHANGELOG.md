# Changelog

## 0.3.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-query-builder` will be documented in this file.

## 0.1.0 - 2026-12-15

- First release. Port of `spatie/laravel-query-builder` for Laravel Rust: allow-listed `filter` / `sort` / `include` / `fields` / `append` query parameters applied on top of the framework's model query builder. Filters are exact, partial, begins/ends-with, fixed and dynamic operator, callback, and relation filters, with defaults and ignored values; sorts are fields, relation counts, and callbacks, with a default sort; includes are relations, counts, exists checks, callbacks, and nested paths allow-listed level by level; sparse fields and appends are validated and reported back for response shaping. Unlisted names are typed `400` errors naming what is allowed and never reach SQL, and every list a client sends is bounded by a configurable limit.
