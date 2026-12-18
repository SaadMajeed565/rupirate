# rupirate-feed — completion report

Loop worker verdict: **clean**. The package meets all three bars:
rich featured, production ready, clean docs.

## Verdicts

- **Rich featured: yes.** Every gap against upstream Spatie
  `spatie/laravel-feed` (PHP views read live) and Spatie's own Rust
  port `spatie-laravel-feed` 0.1.3 (usage, customization, and HTTP docs
  read live) is built, except the items listed under "Deliberately not
  built" in `FEED-FEATURES-REPORT.md` (no caching, no MiniJinja view
  name, no `register_feed` free function, RSS default instead of
  Atom, no HTML sanitizing — all documented with reasons).
- **Production ready: yes.** Full suite passes, clippy 0 warnings,
  `cargo fmt --check` clean, `cargo publish --dry-run` passes,
  testbed `cargo check` passes.
- **Clean docs: yes.** README 82 lines (spec: 80–150),
  DOCUMENTATION.md 477 lines, install snippets say 0.1.0, 0 em-dashes,
  0 testbed mentions, every TOC link verified against a real heading,
  doc examples checked against the real API.

## Tests

- Before: 7 (4 unit + 3 integration).
- After: 31 (21 unit + 10 integration), 0 failed.
- New coverage: full RSS/Atom/JSON field rendering, URL resolution
  (origin ids, joins, percent-encoding, `urn:` ids), URL and scheme
  rejection, forbidden XML characters, RSS date range, empty Atom
  error, empty RSS/JSON feeds, discovery links, custom renderer,
  `Feedable`, stylesheet, config default format, async/fallible
  loaders, loader error status, rendering error to 500, HEAD, and
  registry has/unregister.
- Output verified with a real parser: the rendered RSS and Atom parse
  as XML (Python `xml.etree`), the JSON parses as JSON.

## Security findings (all proven live with throwaway tests, then fixed)

1. Control characters (`\x00`, `\x01`) in titles passed through
   `escape` unchanged, producing XML no reader can parse. Now
   `FeedError::InvalidXmlCharacter`.
2. `FEED_DEFAULT_FORMAT` was defined but ignored; the route always
   served RSS. Now honored, with precedence
   `?format=` > feed format > config > RSS.
3. JSON `feed_url` equalled `home_page_url` (no distinct feed URL).
   Now `feed_url` is a separate field defaulting to the home page URL.
4. An empty Atom feed silently invented `<updated>` from `Utc::now()`.
   Now `FeedError::MissingUpdated`.
5. RSS dropped `FeedItem.content` entirely. Now the description falls
   back to content when there is no summary.
6. Relative ids were emitted bare (`<id>1</id>`), not valid IRIs. Now
   resolved against the origin.
7. `javascript:`, `ftp:`, and `data:` item links were emitted as-is.
   Now rejected with `FeedError::InvalidScheme`.

## What changed

- `src/feed.rs`: rewritten (324 → ~1,160 lines with tests). New item
  fields (author email, categories, enclosure, image), new feed
  metadata (feed URL, language, image, favicon, copyright, generator,
  stylesheet, explicit updated, format, discovery/content-type
  overrides, custom renderer), `Feedable`, `FeedRenderer`,
  `discovery_links`, URL resolution, typed rendering errors.
- `src/error.rs`: new `FeedError` enum (6 variants).
- `src/registry.rs`: async builders (`register_async`,
  `register_fallible`, `register_items`), `has`, `unregister`.
- `src/http.rs`: async build, format precedence, loader errors keep
  status, rendering errors become 500.
- `src/config.rs`: documented `FEED_DEFAULT_FORMAT`.
- `src/provider.rs`: registers `FeedConfig` singleton, async-loader
  doc example.
- `src/lib.rs`: new exports (`FeedError`, `Enclosure`, `Feedable`,
  `FeedRenderer`, `discovery_links`).
- `Cargo.toml`: added `url = "2"` (already in the lockfile via
  laravel-rust; also used by rupirate-medialibrary).
- Docs: README rewritten to the two-file spec (82 lines),
  DOCUMENTATION.md written (477 lines), CHANGELOG 0.1.0 entry
  rewritten for the full feature set.
- Version stays 0.1.0. Install snippets say 0.1.0. Not published, not
  pushed (loop only, per the task).

## Caveats (honest)

- Never run in a real app. The audit was mine, not independent.
- Design defaults are mine, not the user's (listed in
  `FEED-FEATURES-REPORT.md`).
- No database is involved, so there is no SQLite/Postgres question.
  Redis was never tested and is not involved.
- Upstream Rust's `spatie_feed` crate exists on crates.io (0.1.3);
  this is the rupirate port of the same upstream, not that crate.

## Unsure behaviors (for the user to verify)

- RSS `<author>` as `Name <email>` follows upstream PHP, not the
  RSS-spec email-first form.
- Unknown `?format=` values fall back to RSS instead of erroring.
- The RSS four-digit-year rule (years 1000–9999) is my own bound for
  `TimestampOutOfRange`; upstream only says dates outside RSS's
  supported range error.
- The feed-level JSON `authors` list comes from unique item author
  names, matching upstream PHP; author emails are not included there
  because JSON Feed author objects have no email field.

## Phase A finisher pass, 0.2.2 (2026-12-15, local only)

Partial work re-audited and finished: `FeedFormat::try_from_name`
(unknown `?format=` is a 400), credential-URL refusal with redacted
errors, item-id scheme allowlist, required-field and media-type
validation, `MAX_FEED_ITEMS` / `MAX_FEED_BYTES` caps, registry name
validation. Finisher fixes: the partial tree did not compile (stray
validation block pasted into `to_atom`); protocol-relative credential
URLs leaked the password in the error; changelog variant notes.
Tests: 32 unit + 10 package, green in an isolated copy; facade
feature compiles. Not published, not pushed, no commit.
