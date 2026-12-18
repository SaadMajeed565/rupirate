# rupirate-site-search — completion report (Phase A batch E, 2026-12-15)

Version 0.2.1 -> 0.3.0 (local only). Facade constraint updated 0.2 -> 0.3.

## Positioning vs framework search (verified in installed laravel-rust 0.3.0)
- Framework `laravel::search` is full model search: `#[model(searchable)]`, field weights/prefix/full-text/filterable/sortable, database + Meilisearch/Typesense/Turbopuffer/custom engines, sync on model writes, `search:import`/`search:flush`.
- This crate does not duplicate that core: it crawls rendered pages, extracts HTML text/headings, indexes non-model documents, and serves snippets/section links/profiles/a public JSON route. Overlap is only hand-indexing model-like records, which docs now steer to the framework. Recommendation: keep, positioned as page/document search; do not grow it into a model-search competitor.

## API before/after
- `Searchable` trait renamed `Indexable` (collided with `laravel::search::Searchable`); deprecated aliases kept. `profiles_api()` concept accessor added; `tokenize`/`STOPWORDS` exported.

## Defects fixed
- Document removal/re-index scanned every posting list; now per-document term lists. Limited/paged search materialized snippets + clones for every match; now only the returned slice.
- `javascript:`/`data:` document URLs and unsafe anchors could reach rendered hrefs; sanitized at index time. Document fields/entries/extras capped; config values clamp; scores saturate (title-boost overflow).
- Index/profiles files: unbounded load, unvalidated hand-edited profiles, non-atomic writes. Now size-capped, validated/clamped on load, atomic.
- Crawl start URLs accepted embedded credentials and echoed the URL in errors; rejected and not echoed. Public `CrawlConfig` fields clamp before reaching the crawler.

## Tests
53 passed (39 unit, 13 package, 1 doc + 1 ignored). Facade feature `site_search` compiles (check).

## Caveats
- In-memory per process; exact-token only (no stemming/prefix/typos/accent folding); English stopwords; no JS rendering; provider registers `GET /search` unconditionally.
- Audit was my own; not run in a real app; crawl proofs are local/fake, not a live public site.
