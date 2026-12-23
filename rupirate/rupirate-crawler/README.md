# rupirate-crawler

[![crates.io](https://img.shields.io/crates/v/rupirate-crawler.svg)](https://crates.io/crates/rupirate-crawler)
[![downloads](https://img.shields.io/crates/d/rupirate-crawler.svg)](https://crates.io/crates/rupirate-crawler)
[![license](https://img.shields.io/crates/l/rupirate-crawler.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-crawler/LICENSE)
[![docs.rs](https://docs.rs/rupirate-crawler/badge.svg)](https://docs.rs/rupirate-crawler)

A small web crawler for Rust. You give it one start URL, it fetches pages breadth-first, extracts links, and calls your observer for every response. You use it to collect every page on a site, check a site for broken links, or feed pages into your own processing. It is a plain Rust library: no service provider, no migrations, and no config file.

## Features

- Breadth-first crawling with depth, page, and time limits, and a finish reason that says why the crawl stopped.
- Crawl profiles, subdomain and www matching, and always/never wildcard patterns for filtering URLs.
- `robots.txt`, meta robots, and `X-Robots-Tag` nofollow, with `Crawl-delay` support.
- Concurrent fetching, adaptive throttling, and a fixed politeness delay.
- Custom URL parsers: links, images, scripts, stylesheets, Open Graph images, and sitemaps.
- Fake mode for tests, custom queues for resuming crawls, and a JavaScript rendering hook.
- Response handling: status codes, headers, MIME filtering, and a body size cap.
- SSRF protection: non-public hosts are blocked at the pre-flight check and again at connect time, unless you opt in.
- Bounded by default: redirect limit, discovered-URL cap, body cap, and credentials scoped to the start origin.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["crawler"] }
```

```bash
# Or with cargo:
cargo add rupirate --features crawler
```

Or install the crate directly:

```toml
[dependencies]
rupirate-crawler = "0.3.0"
```

Examples use the facade paths (`rupirate::crawler::...`). If you installed the crate directly, use `rupirate_crawler::...` instead.

## Quick Start

This example crawls a two-page docs site in fake mode, so it runs with no network. For a real crawl, drop the `.fake(...)` call and pass a public start URL:

```rust
use std::collections::HashMap;

use rupirate::crawler::{Crawler, CrawlerError, FakeResponse, Observer, Page};

struct Collector(Vec<String>);

impl Observer for Collector {
    fn on_page(&mut self, page: &Page) {
        self.0.push(page.url.clone());
    }
}

fn main() -> Result<(), CrawlerError> {
    let mut pages = HashMap::new();
    pages.insert(
        "https://example.com/docs".into(),
        FakeResponse::html("<a href=\"/docs/guide\">Guide</a>"),
    );
    pages.insert(
        "https://example.com/docs/guide".into(),
        FakeResponse::html("<p>Guide</p>"),
    );

    let mut seen = Collector(vec![]);
    let report = Crawler::new()
        .fake(pages)
        .crawl("https://example.com/docs", &mut seen)?;

    assert_eq!(report.pages_crawled, 2);
    assert_eq!(seen.0.len(), 2);
    Ok(())
}
```

The defaults stop at depth 3 and 100 pages, follow only same-host links, respect `robots.txt`, and block non-public hosts. A local test server needs `.allow_private_hosts(true)`.

## Configuration

This crate reads no environment variables. You configure everything on the `Crawler` builder, and the builder methods chain. `Crawler` is `Clone`. The defaults that matter most:

| Setting | Method | Default |
|---|---|---|
| Depth | `max_depth` | `3` |
| Page limit | `max_pages` | `100` |
| Delay between requests | `delay` | `100ms` |
| Per-request timeout | `timeout` | `10s` |
| Concurrency | `concurrency` | `1` |
| Respect `robots.txt` | `respect_robots` | `true` |
| Private hosts | `allow_private_hosts` | `false` |
| Body cap | `max_body_bytes` | `10 MiB` |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-crawler/DOCUMENTATION.md) for the full guide: limits, profiles, robots handling, pacing, parsers, resuming, errors, and the full configuration reference.

## Limitations

- The crawler is blocking and single-process. It has no async API.
- Link parsing is regex based, not a full HTML parser: a `>` inside an attribute value is not handled.
- With a proxy, the proxy resolves hostnames, so the connect-time DNS filter cannot run. The pre-flight SSRF check still does, and the proxy is trusted.
- JavaScript rendering needs a renderer you provide. No browser is bundled.
- No retry logic and no cookie store: a failed request is reported once through `on_error`, and cookies do not carry between pages.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-crawler/LICENSE).
