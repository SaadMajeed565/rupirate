# rupirate-crawler

A small web crawler: fetch pages, follow links, observe responses.

Crawl a website from one start URL: fetch pages, extract links, and handle each response through an observer. It is inspired by Spatie `spatie/crawler` for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Spatie or Laravel. You use it to collect every page on a site, check a site for broken links, or feed pages into your own processing.

## Features

- Breadth-first crawling with depth, page, and time limits, and a finish reason that says why the crawl stopped.
- Crawl profiles, subdomain and www matching, and always/never wildcard patterns for filtering URLs.
- `robots.txt`, meta robots, and `X-Robots-Tag` nofollow, with `Crawl-delay` support.
- Concurrent fetching, adaptive throttling, and a fixed politeness delay.
- Custom URL parsers: links, images, scripts, stylesheets, Open Graph images, and sitemaps.
- Fake mode for tests, custom queues for resuming crawls, and a JavaScript rendering hook.
- Response handling: status codes, headers, MIME filtering, and a body size cap.
- SSRF protection: non-public hosts are blocked at the pre-flight check and again at connect time (DNS rebinding), unless you opt in.
- Bounded by default: redirect limit, discovered-URL cap, body cap, and credentials scoped to the start origin.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["crawler"] }
```

```bash
# Or with cargo:
cargo add rupirate --features crawler
```

Examples use the facade paths (`rupirate::crawler::`). If you installed the crate directly, use `rupirate_crawler::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-crawler = "0.2"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-crawler = { path = "../rupirate-crawler" }
```

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::crawler::{Crawler, FakeResponse, Observer, Page};
use std::collections::HashMap;

struct Collector(Vec<String>);

impl Observer for Collector {
    fn on_page(&mut self, page: &Page) {
        self.0.push(page.url.clone());
    }
}

let mut pages = HashMap::new();
pages.insert("https://example.com/".into(), FakeResponse::html("<a href=\"/about\">About</a>"));
pages.insert("https://example.com/about".into(), FakeResponse::html("<p>About us</p>"));

let mut seen = Collector(vec![]);
let report = Crawler::new()
    .fake(pages)
    .crawl("https://example.com/", &mut seen)
    .unwrap();
assert_eq!(report.pages_crawled, 2);
assert_eq!(seen.0.len(), 2);
```

For a real crawl, drop the `.fake(...)` call and pass a public start URL.
Local test servers need `.allow_private_hosts(true)`.

## Configuration

This crate has no environment variables, no config file, and no service provider. You configure everything on the `Crawler` builder. The builder methods chain, and `Crawler` is `Clone`.
See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-crawler/DOCUMENTATION.md) for the defaults.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-crawler/DOCUMENTATION.md) for the full guide.

## Limitations

- The crawler is blocking and single-process: one HTTP client per crawl, no async API.
- Link parsing is regex based, not a full HTML parser: a `>` inside an attribute value is not handled.
- With a proxy, the proxy resolves hostnames, so the connect-time DNS filter cannot run; the pre-flight SSRF check still does, and the proxy is trusted.
- Custom headers are scoped to the start origin, but a cross-host redirect from the start origin still carries non-sensitive custom headers (the HTTP client strips `Authorization` and `Cookie` itself).
- JavaScript rendering needs a renderer you provide; no browser is bundled.

## License

MIT
