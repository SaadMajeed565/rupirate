# rupirate-sitemap

XML sitemaps for Laravel Rust.

You build a sitemap by hand or by crawling your site, and serve it at `GET /sitemap.xml`. It covers urlsets, sitemap indexes, Google image, video, and news extensions, alternate language versions, splitting large sitemaps, and grouped files. It is inspired by Spatie `spatie/laravel-sitemap` for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Spatie or Laravel.

## Features

- Build a sitemap by hand (`Sitemap`, `Url`) or crawl the site (`SitemapGenerator`, `crawl`).
- Google extensions: images, videos, news, and alternate language versions.
- Split sitemaps over the limit into chunk files with an index, or group URLs into several files.
- Same-host crawler with robots.txt, nofollow, crawl depth, concurrency, timeout, and redirects.
- Sitemap indexes, XSL stylesheets, gzip output, and `validate()` checks.
- `GET /sitemap.xml` route and `sitemap:generate` command.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["sitemap"] }
```

```bash
# Or with cargo:
cargo add rupirate --features sitemap
```

Examples use the facade paths (`rupirate::sitemap::`). If you installed the crate directly, use `rupirate_sitemap::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-sitemap = "0.3.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-sitemap = { path = "../rupirate-sitemap" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::sitemap::SitemapServiceProvider);
})
```

## Quick Start
The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::sitemap::{Changefreq, Sitemap, Url};

let sitemap = Sitemap::new("https://example.com")
    .add_url("/")
    .add(
        Url::new("https://example.com/blog/hello-world")
            .lastmod("2026-12-01")
            .changefreq(Changefreq::Weekly)
            .priority(0.8),
    );
let xml = sitemap.to_xml()?;
sitemap.save(None)?; // writes the configured path
```

The sitemap is now served at `GET /sitemap.xml`. To crawl the site instead of listing URLs by hand, call `rupirate::sitemap::crawl(&sitemap, 200).await` before you save.

## Configuration

| Variable | Default | Description |
| --- | --- | --- |
| `SITEMAP_BASE_URL` | `http://localhost` | Base URL the sitemap is built for, and the crawl start. |
| `SITEMAP_DEFAULT_CHANGEFREQ` | `weekly` | Default changefreq for URLs added without one. |
| `SITEMAP_DEFAULT_PRIORITY` | `0.5` | Default priority for URLs added without one. |
| `SITEMAP_PATH` | `public/sitemap.xml` | Default output path for `sitemap:generate`. |
| `SITEMAP_CRAWL_MAX_PAGES` | `200` | Maximum pages the crawler visits. |
| `SITEMAP_STYLESHEET` | _(unset)_ | XSL stylesheet URL for human-readable sitemaps. Unset means none. |
| `SITEMAP_MAX_TAGS_PER_SITEMAP` | `0` | Maximum URLs per file before `save` splits. `0` disables splitting. |
| `SITEMAP_CRAWL_TIMEOUT_SECS` | `10` | Per-request timeout in seconds for the crawler. |
| `SITEMAP_CRAWL_CONCURRENCY` | `10` | Concurrent requests the crawler makes. |
| `SITEMAP_CRAWL_MAX_DEPTH` | `0` | How deep the crawler follows links. `0` means no limit. |
| `SITEMAP_RESPECT_ROBOTS` | `true` | Whether the crawler honours `robots.txt`. |
| `SITEMAP_USER_AGENT` | `rupirate-sitemap/<crate version>` | User-Agent sent by the crawler. The default tracks the crate version. |
| `SITEMAP_SERVE_INDEX` | `false` | Serve the shared sitemap index at `GET /sitemap-index.xml`. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sitemap/DOCUMENTATION.md) for the full guide.

## Limitations

- Pages whose links only exist after JavaScript runs are not discovered. The crawler is a plain HTTP client and does not execute JavaScript.
- `Crawl-delay` from `robots.txt` is parsed and exposed on `RobotsRules`, but the concurrent crawler does not sleep to honour it.
- Bodies without a `Content-Length` header are buffered fully before the size cap applies, so a very large page without that header can use more memory.
- Crawling runs inside the application context only (a request, a command, or `Application::scope`). The framework HTTP client panics outside it.

## License

MIT
