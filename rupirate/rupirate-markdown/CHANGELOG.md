# Changelog

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-markdown` will be documented in this file.

## 0.1.0 — 2026-12-15

- First release. Markdown to safe HTML in the shape of `spatie/laravel-markdown`: injectable `Markdown` renderer, `markdown` MiniJinja filter, and a `.md` view engine through the framework's view extension point.
- GitHub-flavored defaults: tables, strikethrough, task lists, footnotes, alerts, bare-URL autolinks, heading slug anchors with deduplication and optional permalinks, YAML front matter (subset parser) with values and headings returned for tables of contents.
- Sanitization policies: raw HTML escaped by default with URL scheme filtering (obfuscated spellings included) and an allowlist sanitizer pass, allowlisted raw HTML for trusted authors, and an explicit unsafe opt-out for fully trusted documents.
- Plain-text extraction, per-surface `MarkdownOptions`, and `MARKDOWN_*` environment configuration validated at boot.
