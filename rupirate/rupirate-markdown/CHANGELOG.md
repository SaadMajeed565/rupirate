# Changelog

## 0.3.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-markdown` will be documented in this file.

## 0.1.0 — 2026-12-15

- First release. Markdown to safe HTML in the shape of `spatie/laravel-markdown`: injectable `Markdown` renderer, `markdown` MiniJinja filter, and a `.md` view engine through the framework's view extension point.
- GitHub-flavored defaults: tables, strikethrough, task lists, footnotes, alerts, bare-URL autolinks, heading slug anchors with deduplication and optional permalinks, YAML front matter (subset parser) with values and headings returned for tables of contents.
- Sanitization policies: raw HTML escaped by default with URL scheme filtering (obfuscated spellings included) and an allowlist sanitizer pass, allowlisted raw HTML for trusted authors, and an explicit unsafe opt-out for fully trusted documents.
- Plain-text extraction, per-surface `MarkdownOptions`, and `MARKDOWN_*` environment configuration validated at boot.
