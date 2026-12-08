# Changelog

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
