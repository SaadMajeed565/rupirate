# rupirate-sitemap

[![crates.io](https://img.shields.io/crates/v/rupirate-sitemap.svg)](https://crates.io/crates/rupirate-sitemap)
[![downloads](https://img.shields.io/crates/d/rupirate-sitemap.svg)](https://crates.io/crates/rupirate-sitemap)
[![license](https://img.shields.io/crates/l/rupirate-sitemap.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sitemap/LICENSE)
[![docs.rs](https://docs.rs/rupirate-sitemap/badge.svg)](https://docs.rs/rupirate-sitemap)

Sitemap builds XML sitemaps for your Laravel Rust application, so search engines get a map of your site. You build the map by hand, URL by URL, or you let the package crawl the site and build it for you. The result is a `<urlset>` served at `GET /sitemap.xml` or written to disk, with Google image, video, and news extensions, alternate language versions, sitemap indexes, and splitting for large sites.

## Features

- Build a sitemap by hand (`Sitemap`, `Url`) or crawl the site (`SitemapGenerator`, `crawl`).
- Google extensions: images, videos, news, and alternate language versions.
- Split sitemaps over the limit into chunk files with an index, or group URLs into several files.
- A same-host crawler with `robots.txt`, nofollow, crawl depth, concurrency, timeout, and redirects.
- Sitemap indexes, XSL stylesheets, gzip output, and `validate()` checks.
- A `GET /sitemap.xml` route and a `sitemap:generate` command.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["sitemap"] }
```

```bash
cargo add rupirate --features sitemap
```

Or install the crate directly:

```toml
[dependencies]
rupirate-sitemap = "0.3.1"
```

Examples use the facade paths (`rupirate::sitemap::`). If you installed the crate directly, use `rupirate_sitemap::` instead.

Register the provider:

```rust
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(rupirate::sitemap::SitemapServiceProvider);
});
```

The provider registers the shared `Sitemap`, `SitemapIndex`, and `SitemapGenerator` services, the `GET /sitemap.xml` route, and the `sitemap:generate` command. No migration is needed, and there is no config file to write: every setting comes from an environment variable and has a default.

## Quick Start

Build a sitemap by hand and render it:

```rust
use rupirate::sitemap::{Changefreq, Sitemap, SitemapError, Url};

pub fn blog_sitemap() -> Result<String, SitemapError> {
    let sitemap = Sitemap::new("https://example.com")
        .add_url("/")
        .add_url("/about")
        .add(
            Url::new("https://example.com/blog/hello-world")
                .lastmod("2026-12-01")
                .changefreq(Changefreq::Weekly)
                .priority(0.8),
        );
    sitemap.to_xml()
}
```

`to_xml()` returns a `Result`, because a URL that cannot be rendered fails loudly instead of producing broken XML. Write the file with `sitemap.save(None)`, which uses the configured path (`public/sitemap.xml` by default).

To serve the sitemap at `GET /sitemap.xml`, add URLs to the shared service the provider registered. The route serves that service, not a sitemap you built locally:

```rust
use laravel::container::Inject;
use rupirate::sitemap::Sitemap;

pub async fn publish(sitemap: Inject<Sitemap>) {
    sitemap.add_url_mut("/");
    sitemap.add_url_mut("/blog/hello-world");
}
```

To crawl the site instead of listing URLs by hand, run `cargo run -- sitemap:generate --crawl`, or call `rupirate::sitemap::crawl(&sitemap, 200).await` inside the application.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `SITEMAP_BASE_URL` | `http://localhost` | Base URL the sitemap is built for, and the crawl start. |
| `SITEMAP_DEFAULT_CHANGEFREQ` | `weekly` | Default changefreq for URLs added without one. |
| `SITEMAP_DEFAULT_PRIORITY` | `0.5` | Default priority for URLs added without one. |
| `SITEMAP_PATH` | `public/sitemap.xml` | Default output path for `sitemap:generate`. |
| `SITEMAP_CRAWL_MAX_PAGES` | `200` | Maximum pages the crawler visits. |
| `SITEMAP_STYLESHEET` | unset | XSL stylesheet URL for human-readable sitemaps. Unset means none. |
| `SITEMAP_MAX_TAGS_PER_SITEMAP` | `0` | Maximum URLs per file before `save` splits. `0` disables splitting. |
| `SITEMAP_CRAWL_TIMEOUT_SECS` | `10` | Per-request timeout in seconds for the crawler. |
| `SITEMAP_CRAWL_CONCURRENCY` | `10` | Concurrent requests the crawler makes. |
| `SITEMAP_CRAWL_MAX_DEPTH` | `0` | How deep the crawler follows links. `0` means no limit. |
| `SITEMAP_RESPECT_ROBOTS` | `true` | Whether the crawler honours `robots.txt`. |
| `SITEMAP_USER_AGENT` | `rupirate-sitemap/<crate version>` | User-Agent sent by the crawler. The default tracks the crate version. |
| `SITEMAP_SERVE_INDEX` | `false` | Serve the shared sitemap index at `GET /sitemap-index.xml`. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sitemap/DOCUMENTATION.md) for the full guide: building by hand, extensions, splitting and grouping, indexes, validation, and crawling.

## Limitations

- Pages whose links only exist after JavaScript runs are not discovered. The crawler is a plain HTTP client and does not execute JavaScript.
- `Crawl-delay` from `robots.txt` is parsed and exposed on `RobotsRules`, but the concurrent crawler does not sleep to honour it.
- Bodies without a `Content-Length` header are buffered fully before the size cap applies, so a very large page without that header can use more memory.
- Crawling runs inside the application context only (a request, a command, or `Application::scope`). The framework HTTP client panics outside it.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sitemap/LICENSE).
