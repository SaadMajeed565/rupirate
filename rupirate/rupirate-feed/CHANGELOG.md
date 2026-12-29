# Changelog

## 0.5.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.4.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.3.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-feed` will be documented in this file.

## 0.3.0 — 2026-12-15

- Breaking (pre-ship semver pass, hence 0.3.0 not 0.2.2): `FeedError` gained variants and the `escape` helper is no longer public, so exhaustive matches and any `escape` callers must update.
- Added `FeedFormat::try_from_name`; an unknown `?format=` on the feed route is now a 400 instead of a silent RSS feed. Registered feed names are validated as one path segment at registration, and `FeedRegistry::names` is sorted.
- Hardening: URLs with embedded credentials are refused and never echoed in errors; absolute item ids are limited to http, https, urn, and tag schemes; empty feed title, item id, item title, or item link fails rendering (`FeedError::MissingField`); media type overrides and enclosure media types with control or quote characters are refused; rendering is capped at `MAX_FEED_ITEMS` (10,000) items (`FeedError::TooManyItems`); author emails with whitespace are refused (`FeedError::InvalidField`); an email-only Atom author uses the email as `<name>`; the doubled `rupirate/` segment in the documentation URLs is fixed; `to_rss`/`to_atom`/`to_json` ignore a custom renderer (only `render` uses it); protocol-relative links cannot smuggle credentials past the URL check; empty image/favicon/stylesheet/enclosure/author/category values and a malformed language tag fail rendering instead of resolving to the home page or emitting invalid Atom; total feed text is capped at `MAX_FEED_BYTES` (64 MiB, `FeedError::TooLarge`); feed names `.` and `..` are refused at registration. Note: `FeedError` gained the `MissingField`, `InvalidMediaType`, `TooManyItems`, `TooLarge`, and `InvalidField` variants, so exhaustive matches on it need new arms; the internal `escape` helper is no longer public.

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
