# Changelog

## 0.5.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.
- Laravel Rust 0.7: Typesense `null` filters and Meilisearch range/list comparisons with `null` now return errors in framework search.

## 0.4.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.
- The `rupirate-crawler` requirement moves to the 0.3 line.

## 0.3.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.3.0 — 2026-12-15

- Quality sweep, with honest positioning against the framework: Laravel Rust ships full model search (`laravel::search`), so this crate is for what that does not cover — crawling rendered pages and searching non-model content. Docs and crate docs now say so.
- Breaking/deprecated: the `Searchable` trait is renamed `Indexable` (it collided with `laravel::search::Searchable`); `Searchable` and `index_searchable` remain as deprecated aliases.
- Performance: removing/re-indexing a document touches only its own terms; limited and paged searches materialize snippets only for the returned slice, not every match.
- Security/bounds: document URLs are sanitized at index time (`javascript:`/`data:` become `#`) and anchors are fragment-safe; document fields, entries, and extras are capped; config values clamp (title boost, limits, crawl pages); scores saturate; index/profiles files are size-capped, validated on load, and written atomically; crawl start URLs reject embedded credentials and are not echoed in errors; hand-edited profile crawl settings clamp before use.
- New: `profiles_api()` concept accessor, `tokenize` and `STOPWORDS` exported.

## 0.2.1 — 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in README.md and DOCUMENTATION.md are now absolute GitHub URLs so they work from crates.io.

## 0.2.0 — 2026-12-09

- Move to laravel-rust 0.3: sqlx removed, unified database API (framework pin only).

## 0.1.3 — 2026-12-08

- Docs only: all code examples now use the facade paths (`rupirate::site_search::`); the import-path note now says direct installs use `rupirate_site_search::`.

## 0.1.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install instructions first, with the direct install as the alternative.

## 0.1.1 — 2026-12-08

- Docs only: README now shows the facade install instructions.

## 0.1.0 — 2026-12-08

- Initial release.
- `SiteSearch` in-memory inverted index: `index` / `index_items` /
  `index_searchable`, `remove`, `clear`, `get`, ANDed `search` with
  title boost and stopwords, JSON `save_to_file` / `load_from_file`.
- `Document` + `Searchable` trait for models, with `description`,
  heading `entries`, custom `extra` properties, and `date_modified`.
- Search results with plain and highlighted (`<em>`) snippets,
  section anchors (`url_with_anchor`), kind filtering, and
  pagination (`search_paged`, total count, `has_more`).
- Site crawling on `rupirate-crawler`: same-origin and path-subtree
  rules, `robots.txt`, SSRF protection, staged commits, stale-page
  removal on re-crawl. HTML extraction skips script, style, nav,
  footer, template, and `data-no-index` subtrees and honors robots
  noindex, `X-Robots-Tag`, and `site-search-do-not-index`.
- Search profiles (`SearchProfile`, saved to a JSON file) with
  `site-search:create-profile`, `site-search:crawl`, and
  `site-search:profiles` commands.
- `GET /search?q=…` JSON route with `limit`, `page`, and `kind`
  parameters.
- `site-search:stats`, `site-search:clear`, `site-search:save`,
  `site-search:load` commands.
