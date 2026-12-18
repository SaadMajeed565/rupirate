# rupirate-robots-txt

Parse robots.txt, robots meta tags, and X-Robots-Tag headers.

You parse a robots.txt document and ask whether a crawler may fetch a URL, read the crawl delay for an agent, list the declared sitemaps, or generate a document with a builder. One `Robots` checker combines robots.txt with a page's meta tag and response headers over HTTP. It is inspired by Spatie `spatie/robots-txt` for Laravel PHP and its Rust port, rebuilt natively in Rust. It is not affiliated with Spatie or Laravel.

## Features

- Parse robots.txt with user-agent groups, Allow and Disallow rules, wildcards, end anchors, crawl delays, and sitemap directives.
- Decide access for a path or a full URL, with the longest matching rule winning and Allow winning ties.
- Explain a denial with `why_disallows` or `check`, and read crawl delays as written or as validated seconds, with wildcard fallback.
- Partial user-agent matching, plus `ignore_global_group` to exclude the wildcard group.
- Load a document from a local file or an HTTP(S) URL, failing open or returning an error.
- Generate a document with `RobotsTxtBuilder` (fallible `try_*` methods reject directive injection), and render a parsed document back with `to_text`.
- Check a page end to end: robots.txt, robots meta tag, and X-Robots-Tag headers, with `Robots`.
- Sitemap directives are collected, so a crawler can discover a site's sitemaps from its robots.txt.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["robots_txt"] }
```

```bash
# Or with cargo:
cargo add rupirate --features robots_txt
```

Examples use the facade paths (`rupirate::robots_txt::`). If you installed the crate directly, use `rupirate_robots_txt::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-robots-txt = "0.2.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-robots-txt = { path = "../rupirate-robots-txt" }
```

## Quick Start
The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::robots_txt::RobotsTxt;

let robots = RobotsTxt::parse(
    "User-agent: *\nDisallow: /admin\nAllow: /admin/login\nCrawl-delay: 1.5\n",
);

assert!(!robots.is_allowed("*", "/admin/dashboard"));
assert!(robots.is_allowed("*", "/admin/login"));
assert!(robots.is_allowed("*", "/blog/hello"));
assert_eq!(robots.crawl_delay(), Some("1.5"));
```

A full URL works too, and the fragment is ignored:

```rust
assert!(!robots.allows("https://example.com/admin/dashboard#top"));
assert!(robots.allows("https://example.com/blog/hello"));
```

## Configuration

This crate has no environment variables, no config file, and no service provider. Behaviour that would be configuration elsewhere is fixed and documented here:

| Setting | Value |
| --- | --- |
| HTTP timeout for `read_from` and `Robots` | 60 seconds (`Robots::timeout` overrides) |
| Redirects followed per HTTP request | 10 |
| Largest source read (file, robots.txt, or page) | 500 KiB (512,000 bytes) |
| Default User-Agent sent on HTTP requests | `rupirate-robots-txt` |

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-robots-txt/DOCUMENTATION.md) for what each value means and how to work around it.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-robots-txt/DOCUMENTATION.md) for the full guide.

## Limitations

- HTTP fetching does not filter private network destinations. Only fetch URLs you trust, and never pass a user supplied URL straight to `read_from` or `Robots`.
- The `Robots` checker is blocking. There is no async API; run it on a blocking worker if you call it from async code.
- Inline comments are stripped and unknown directives are ignored. Upstream PHP turns unknown directives into literal path rules; this crate deliberately does not copy that quirk.
- `crawl_delay` returns the delay as written, as a string. Use `crawl_delay_seconds` for a validated number.
- `Robots` accepts only HTTP(S) page URLs unless you call `allow_local_files(true)`; `try_read_from_url` likewise refuses local paths.

## License

MIT
