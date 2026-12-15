# Changelog

All notable changes to `rupirate-feed` will be documented in this file.

## 0.2.1 — 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in the README and DOCUMENTATION.md are now absolute GitHub URLs, so they work from crates.io. No code changes.

## 0.2.0 — 2026-12-09

- Moved to laravel-rust 0.3 (sqlx removed, unified database API).

## 0.1.3 — 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::feed::`); direct-install import paths are noted after Installation.

## 0.1.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install first, matching the README. No code changes.

## 0.1.1 — 2026-12-08

- Docs only: README now shows the facade install instructions.

## 0.1.0 — 2026-12-08

- Initial release.
- RSS 2.0, Atom 1.0, and JSON Feed 1.1 rendering from one feed definition.
- Named feeds served at `GET /feed/{name}` with `?format=rss|atom|json`, HEAD support, and `FEED_DEFAULT_FORMAT` config.
- Async loaders: `register`, `register_async`, `register_fallible`, and `register_items`; `Feedable` trait for model conversion.
- Feed metadata: feed URL, language, image, favicon, copyright, generator, and XML stylesheet.
- Item fields: author email, categories, enclosures, and images in all three formats.
- URL resolution and validation with typed `FeedError`s; discovery links and custom renderers.
