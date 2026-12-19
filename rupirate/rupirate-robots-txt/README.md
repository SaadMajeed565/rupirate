# rupirate-robots-txt

[![Crates.io](https://img.shields.io/crates/v/rupirate-robots-txt.svg)](https://crates.io/crates/rupirate-robots-txt)
[![Downloads](https://img.shields.io/crates/d/rupirate-robots-txt.svg)](https://crates.io/crates/rupirate-robots-txt)
[![License](https://img.shields.io/crates/l/rupirate-robots-txt.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-robots-txt/LICENSE)
[![docs.rs](https://docs.rs/rupirate-robots-txt/badge.svg)](https://docs.rs/rupirate-robots-txt)

Parse and generate `robots.txt` files, and answer the question every crawler asks: am I allowed to fetch this URL? `RobotsTxt` checks a path against a document's groups with RFC 9309 longest-match rules, `RobotsMeta` reads a page's robots meta tag, `RobotsHeaders` reads `X-Robots-Tag` response headers, and one `Robots` checker combines all three over HTTP. It is a plain library with no framework dependency: use it in a Laravel Rust application, a crawler, or a build step that renders your own `robots.txt`.

## Features

- **RFC 9309 matching.** The longest matching rule wins, `Allow` wins a tie, `*` wildcards and `$` end anchors work, and an exact `Allow` short-circuits even a longer `Disallow`.
- **Decisions with reasons.** `check` reports the deciding rule and group; `why_disallows` lists every governing disallow that matched.
- **Group selection your way.** Exact case-insensitive agent names with wildcard fallback by default, optional partial matching, and an option to ignore the wildcard group.
- **Crawl delays and sitemaps.** Delays as written or as validated seconds, every declared sitemap, the `Host:` mirror value, and the document's groups as data.
- **A builder that validates.** Generate a document group by group; injection characters, bad patterns, and non-URL sitemaps are rejected instead of rendered.
- **Meta tags and headers.** Agent-specific tags and headers, exact token matching (`noindexfoo` is not `noindex`), `none` meaning both, and parameterized directives such as `max-snippet:5`.
- **One checker for a page.** `Robots::may_index` discovers `/robots.txt` on the page's origin, then checks the meta tag and headers, with strict URL entry points that refuse local file paths.
- **Bounded reads.** Every source is capped at 512,000 bytes, HTTP reads time out, and unreadable robots.txt files fail open the way crawlers treat them.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["robots_txt"] }
```

Or with cargo:

```bash
cargo add rupirate --features robots_txt
```

Or install the crate directly:

```toml
[dependencies]
rupirate-robots-txt = "0.2.1"
```

```bash
cargo add rupirate-robots-txt
```

There is no service provider to register and nothing to configure. The examples below use the facade path `rupirate::robots_txt::...`; with a direct install, replace that prefix with `rupirate_robots_txt::...`.

## Quick Start

Your shop publishes this `robots.txt`. Parse it and ask who may fetch what:

```rust
use rupirate::robots_txt::RobotsTxt;

fn main() {
    let robots = RobotsTxt::parse(
        "User-agent: *\n\
         Disallow: /admin/\n\
         Disallow: /checkout/\n\
         Allow: /checkout/help\n\
         \n\
         User-agent: Googlebot\n\
         Crawl-delay: 2\n\
         Disallow: /search\n\
         \n\
         Sitemap: https://shop.example.com/sitemap.xml\n",
    );

    // Every crawler stays out of the admin area.
    assert!(!robots.is_allowed("*", "/admin/orders"));

    // The longer Allow rule opens the checkout help page.
    assert!(robots.is_allowed("*", "/checkout/help"));
    assert!(!robots.is_allowed("*", "/checkout/pay"));

    // Googlebot has its own group, so the wildcard rules do not apply
    // to it: search is closed, the admin area is not.
    assert!(!robots.is_allowed("Googlebot", "/search?q=shoes"));
    assert!(robots.is_allowed("Googlebot", "/admin/orders"));
    assert_eq!(robots.crawl_delay_seconds_for("Googlebot"), Some(2.0));

    assert_eq!(
        robots.sitemaps(),
        ["https://shop.example.com/sitemap.xml".to_string()].as_slice()
    );
}
```

To generate the same kind of document instead of writing it by hand:

```rust
use rupirate::robots_txt::RobotsTxt;

fn main() {
    let text = RobotsTxt::builder()
        .group("*")
        .disallow("/admin/")
        .disallow("/checkout/")
        .allow("/checkout/help")
        .group("Googlebot")
        .crawl_delay(2.0)
        .disallow("/search")
        .done()
        .sitemap("https://shop.example.com/sitemap.xml")
        .build();

    assert!(text.contains("Disallow: /admin/"));
    assert!(text.contains("Sitemap: https://shop.example.com/sitemap.xml"));
}
```

And to check a live page end to end, robots.txt, meta tag, and headers together:

```rust
use rupirate::robots_txt::{Error, Robots};

fn may_index_checkout() -> Result<bool, Error> {
    // Discovers https://shop.example.com/robots.txt, then fetches the
    // page and checks its meta tag and X-Robots-Tag headers. A
    // robots.txt denial answers false without fetching the page.
    Robots::new()
        .user_agent("ShopAuditBot")
        .may_index("https://shop.example.com/checkout/help")
}
```

The `Robots` checker is blocking. In an async application, run it on a blocking worker, or fetch pages with your own HTTP client and parse them with `RobotsTxt`, `RobotsMeta`, and `RobotsHeaders` directly.

## Configuration

There is no configuration file and no environment variables. The two knobs are code: the checker's HTTP timeout (60 seconds by default) and the 512,000 byte source cap, exported as `MAX_SOURCE_BYTES`.

## Documentation

The full guide covers matching rules in detail, group selection, crawl delays, loading from files and URLs, the builder, meta tags, headers, the combined checker, and the API reference: [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-robots-txt/DOCUMENTATION.md).

## Limitations

- HTTP fetching is blocking, with no async client. Parse content fetched by your own client when you need async.
- Fetched URLs are not filtered for private network destinations. Only fetch URLs you trust, and use the strict URL entry points for caller-supplied sources so a path cannot become a local file read.
- One group per agent string: a repeated group replaces the earlier one instead of merging with it.
- Sources over 512,000 bytes are refused rather than truncated.
- The checker answers for indexing and link following. It does not schedule crawls, honour crawl delays for you, or fetch sitemaps.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-robots-txt/LICENSE).
