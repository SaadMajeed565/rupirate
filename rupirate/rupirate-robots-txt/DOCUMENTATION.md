# rupirate-robots-txt

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Parsing robots.txt](#parsing-robotstxt)
- [Checking a URL](#checking-a-url)
- [Why a URL is denied](#why-a-url-is-denied)
- [Crawl delays](#crawl-delays)
- [Sitemaps](#sitemaps)
- [Partial user-agent matches](#partial-user-agent-matches)
- [Ignoring the wildcard group](#ignoring-the-wildcard-group)
- [Loading from a file or URL](#loading-from-a-file-or-url)
- [Generating robots.txt](#generating-robotstxt)
- [Robots meta tags](#robots-meta-tags)
- [X-Robots-Tag headers](#x-robots-tag-headers)
- [Checking a page end to end](#checking-a-page-end-to-end)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You use this crate when your crawler, sitemap generator, or SEO tool needs to respect robots.txt. It answers three questions: may this agent fetch this URL, how long should it wait between requests, and where are the sitemaps. It also reads the two other places a page can forbid indexing, the robots meta tag and the X-Robots-Tag response header.

The core ideas are short. A document is a set of groups, one per user-agent name, plus sitemap lines. Each group holds Allow and Disallow rules. The longest matching rule wins, and Allow wins a tie. A group for a specific agent governs that agent alone; every other agent falls back to the `*` group. A crawl delay is a per-agent pause in seconds, written as text so `1.5` stays `1.5`.

The running example through this guide is a blog at `https://example.com` with this robots.txt:

```text
User-agent: *
Disallow: /admin
Disallow: /search
Allow: /search/about
Disallow: /*?*
Allow: /*?hl=
Crawl-delay: 1.5

User-agent: Googlebot
Disallow: /nogooglebot/

Sitemap: https://example.com/sitemap.xml
```

The wildcard group blocks the admin area and search pages (except the about page), blocks URLs with a query string (except a language parameter), and asks for a 1.5 second delay. Googlebot has its own group that blocks one path only. One sitemap is declared.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["robots_txt"] }
```

```bash
# Or with cargo:
cargo add rupirate --features robots_txt
```

Examples use the facade paths (`rupirate::robots_txt::`). If you installed the crate directly, use `rupirate_robots_txt::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-robots-txt = "0.1.5"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-robots-txt = { path = "../rupirate-robots-txt" }
```

There is no service provider to register and no migration to run. The crate is a plain library, so you use it from any Rust code.

## Getting Started
The examples below use the rupirate facade, the recommended way to use this package.

Parse the running example and ask whether a URL may be fetched:

```rust
use rupirate::robots_txt::RobotsTxt;

let text = r#"User-agent: *
Disallow: /admin
Disallow: /search
Allow: /search/about
Crawl-delay: 1.5

User-agent: Googlebot
Disallow: /nogooglebot/

Sitemap: https://example.com/sitemap.xml
"#;

let robots = RobotsTxt::parse(text);
assert!(!robots.is_allowed("*", "/admin/dashboard"));
assert!(robots.is_allowed("*", "/search/about"));
assert!(!robots.is_allowed("Googlebot", "/nogooglebot/page"));
assert_eq!(robots.crawl_delay(), Some("1.5"));
assert_eq!(robots.sitemaps(), ["https://example.com/sitemap.xml"]);
```

You get a `RobotsTxt` back. Query it with a user-agent name and a path or a full URL, read the delay, and list the sitemaps. Parsing never fails: unknown directives and malformed lines are ignored, and a document with no matching rule allows everything.

## Parsing robots.txt

In `src/txt.rs`, `RobotsTxt::parse` takes the document text and returns a `RobotsTxt`. `RobotsTxt::new` and `RobotsTxt::create` are aliases for it. `content()` returns the source text exactly as parsed.

```rust
use rupirate::robots_txt::RobotsTxt;

let robots = RobotsTxt::parse("User-agent: *\nDisallow: /admin\n");
assert_eq!(robots.content(), "User-agent: *\nDisallow: /admin\n");
```

Comments start at `#` and run to the end of the line, so `Disallow: /admin # keep out` means `Disallow: /admin`. A directive without a colon works too: `User-agent *` and `Disallow /admin` are accepted, matching upstream. Directive names are case-insensitive and values are trimmed. Paths are case-sensitive.

### How groups are formed

A group starts with one or more consecutive `User-agent:` lines, followed by the rules for those agents. A rule line (Allow or Disallow) ends the user-agent list, so the next `User-agent:` line starts a new group. A `Crawl-delay:` line does not end the list, so a `User-agent:` line after only a crawl delay extends the same group. This matches upstream PHP and Rust behaviour.

```rust
use rupirate::robots_txt::RobotsTxt;

// The Disallow lands in both groups: the Crawl-delay did not end the list.
let robots = RobotsTxt::parse("User-agent: *\nCrawl-delay: 10\nUser-agent: Googlebot\nDisallow: /b\n");
assert!(!robots.is_allowed("OtherBot", "/b/page"));
assert!(!robots.is_allowed("Googlebot", "/b/page"));
```

A repeated group for the same agent replaces that agent's earlier rules. Its crawl delay is kept unless the new group sets one.

```rust
use rupirate::robots_txt::RobotsTxt;

let robots = RobotsTxt::parse("User-agent: *\nDisallow: /a\nCrawl-delay: 5\n\nUser-agent: *\nDisallow: /b\n");
assert!(robots.is_allowed("*", "/a/page"));
assert!(!robots.is_allowed("*", "/b/page"));
assert_eq!(robots.crawl_delay(), Some("5"));
```

An empty `Disallow:` means allow everything, so it adds no rule. An empty `User-agent:` line is ignored entirely. Rules are de-duplicated, so the same rule written twice counts once.

## Checking a URL

In `src/txt.rs`, `allows` checks the wildcard agent and `allows_for` checks a named agent. Both take a path or a full URL. `is_allowed` is the same check with the arguments the other way round.

```rust
use rupirate::robots_txt::RobotsTxt;

let robots = RobotsTxt::parse("User-agent: *\nDisallow: /private/\n");
assert!(!robots.allows("https://example.com/private/f"));
assert!(robots.allows("https://example.com/public/f"));
assert!(!robots.allows_for("https://example.com/private/f", "SomeBot"));
assert!(!robots.is_allowed("*", "/private/f"));
```

### What counts as the URL

The query string is part of the match, including an empty `?`. The fragment is ignored. A URL without a path is checked as `/`, as an HTTP request target requires.

```rust
use rupirate::robots_txt::RobotsTxt;

let robots = RobotsTxt::parse("User-agent: *\nDisallow: /search?$\nDisallow: /*?sort=\n");
assert!(!robots.allows("/search?"));
assert!(robots.allows("/search?q=x"));
assert!(!robots.allows("/items?sort=price"));
assert!(robots.allows("/items"));

let root = RobotsTxt::parse("User-agent: *\nDisallow: /$\n");
assert!(!root.allows("https://example.com"));
assert!(root.allows("https://example.com/articles"));
```

Percent escapes are kept as written, so `/caf%C3%A9` only matches that exact spelling. Paths are case-sensitive: `/Admin` does not match a rule for `/admin`.

### How a rule matches

A rule is a prefix match. `*` matches any run of characters except a newline, and a trailing `$` anchors the pattern to the end of the path.

```rust
use rupirate::robots_txt::RobotsTxt;

let robots = RobotsTxt::parse("User-agent: *\nDisallow: /*.pdf$\nDisallow: /tmp/*\n");
assert!(!robots.is_allowed("*", "/files/doc.pdf"));
assert!(robots.is_allowed("*", "/files/doc.pdf?page=1"));
assert!(!robots.is_allowed("*", "/tmp/anything"));
```

The longest matching rule wins, and Allow wins a tie. Rule weights count bytes, including `*` and `$`. An Allow rule that equals the request URI exactly short-circuits the decision, even against a longer Disallow rule.

### Which group governs an agent

Group selection is independent for Allow and Disallow rules. An exact group without Allow entries still falls back to the wildcard group's Allows, while an exact group without Disallow entries does not fall back to the wildcard group's Disallows.

```rust
use rupirate::robots_txt::RobotsTxt;

let robots = RobotsTxt::parse(
    "User-agent: Googlebot\nDisallow: /admin\n\nUser-agent: *\nAllow: /admin/public\nDisallow: /private\n",
);
// The wildcard Allow (14 bytes) beats the exact Disallow (6 bytes).
assert!(robots.is_allowed("Googlebot", "/admin/public/page"));
// The exact Disallow still blocks the rest of /admin.
assert!(!robots.is_allowed("Googlebot", "/admin/other"));
// And the wildcard Disallow is ignored for Googlebot: its own group has Disallows.
assert!(robots.is_allowed("Googlebot", "/private/page"));
```

Agent names match exactly after trimming and lowercasing, so `Googlebot` and `googlebot` are the same group. When no group matches an agent, the wildcard group is used.

## Why a URL is denied

In `src/txt.rs`, `why_disallows` returns `None` for an allowed URL, otherwise the disallow rules behind the decision, specific group first. Each reason is a `Disallow` with the `user_agent` and the `base_path` that matched by literal prefix.

```rust
use rupirate::robots_txt::RobotsTxt;

let robots = RobotsTxt::parse("User-agent: Googlebot\nDisallow: /admin\n\nUser-agent: *\nDisallow: /admin/page\n");
let reasons = robots.why_disallows("/admin/page", "Googlebot").unwrap();
assert_eq!(reasons[0].user_agent, "googlebot");
assert_eq!(reasons[0].base_path, "/admin");
assert_eq!(reasons[1].user_agent, "*");
assert_eq!(reasons[1].base_path, "/admin/page");
```

Reasons use literal prefix checks and do not expand wildcard patterns, so a denial caused only by a pattern such as `/*.pdf$` returns `Some` with an empty list. Use `allows_for` for the decision itself and `why_disallows` only for the explanation.

## Crawl delays

In `src/txt.rs`, `crawl_delay` returns the wildcard group's delay and `crawl_delay_for` returns an agent's delay, both as the string exactly as written. The delay is never rounded: `1.5` stays `"1.5"`.

```rust
use rupirate::robots_txt::RobotsTxt;

let robots = RobotsTxt::parse("User-agent: *\nCrawl-delay: 1.5\n\nUser-agent: Googlebot\nCrawl-delay: 10\n");
assert_eq!(robots.crawl_delay(), Some("1.5"));
assert_eq!(robots.crawl_delay_for("Googlebot"), Some("10"));
assert_eq!(robots.crawl_delay_for("Bingbot"), Some("1.5"));
```

An agent without a delay of its own falls back to the wildcard delay. Partial user-agent matching does not change delay selection. Parse the string yourself when you need seconds as a number.

```rust
use rupirate::robots_txt::RobotsTxt;

let robots = RobotsTxt::parse("User-agent: *\nCrawl-delay: 1.5\n");
let seconds: f64 = robots.crawl_delay().unwrap().parse().unwrap();
assert_eq!(seconds, 1.5);
```

## Sitemaps

In `src/txt.rs`, `sitemaps` returns every sitemap URL declared in the document, in order, de-duplicated.

```rust
use rupirate::robots_txt::RobotsTxt;

let robots = RobotsTxt::parse("User-agent: *\nDisallow: /admin\n\nSitemap: https://example.com/sitemap.xml\nSitemap: https://example.com/sitemap.xml\n");
assert_eq!(robots.sitemaps(), ["https://example.com/sitemap.xml"]);
```

Sitemap lines may appear anywhere in the document. They do not belong to a group and do not end a user-agent list. Upstream Spatie does not collect sitemaps; this is an extra this crate keeps from its first version.

## Partial user-agent matches

In `src/txt.rs`, `with_partial_matches` combines every group whose name occurs inside the supplied user agent, plus the wildcard group. This matches a full crawler token such as `Mozilla/5.0 (compatible; UserAgent007/1.1)` against a group for `UserAgent007`.

```rust
use rupirate::robots_txt::RobotsTxt;

let robots = RobotsTxt::parse("User-agent: UserAgent007\nDisallow: /secret\n\nUser-agent: *\nDisallow: /private\n")
    .with_partial_matches();
assert!(!robots.is_allowed("Mozilla/5.0 (compatible; UserAgent007/1.1)", "/secret"));
assert!(!robots.is_allowed("Mozilla/5.0 (compatible; UserAgent007/1.1)", "/private"));
assert!(robots.is_allowed("OtherBot", "/secret"));
```

`exact_matches_only` restores the default exact matching. Both are consuming setters: they take the parsed document and return it, so you chain them after `parse`.

## Ignoring the wildcard group

In `src/txt.rs`, `ignore_global_group` excludes the wildcard group from rule selection and crawl delays. `include_global_group` restores it (the default).

```rust
use rupirate::robots_txt::RobotsTxt;

let robots = RobotsTxt::parse("User-agent: Googlebot\nDisallow: /x\n\nUser-agent: *\nDisallow: /private\nCrawl-delay: 10\n")
    .ignore_global_group();
assert!(robots.is_allowed("Googlebot", "/private/page"));
assert!(!robots.is_allowed("Googlebot", "/x/page"));
assert_eq!(robots.crawl_delay_for("Googlebot"), None);
```

Use this when your crawler has explicit per-agent rules and must not inherit the wildcard group's restrictions.

## Loading from a file or URL

In `src/txt.rs`, `read_from` loads a local file or an HTTP(S) URL and treats a failed read as an empty document, so crawling is allowed. `try_read_from` returns the error instead.

```rust
use rupirate::robots_txt::RobotsTxt;

let robots = RobotsTxt::read_from("public/robots.txt");
assert!(robots.is_allowed("*", "/blog/hello"));

let loaded = RobotsTxt::try_read_from("https://example.com/robots.txt").unwrap();
assert!(loaded.is_allowed("*", "/blog/hello"));
```

HTTP requests send `rupirate-robots-txt` as the User-Agent, time out after 60 seconds, and follow at most ten redirects. A source larger than 500 KiB (512,000 bytes) is rejected with `Error::TooLarge` instead of being buffered, following the size limit RFC 9309 recommends. Local files must be UTF-8; HTTP bodies are decoded lossily because pages in the wild are not always UTF-8.

> [!WARNING]
> Only fetch URLs you trust. Loading does not filter private network destinations, so never pass a user supplied URL straight to `read_from` or `try_read_from`. A URL such as `http://169.254.169.254/` would reach the instance metadata service on a cloud host.

## Generating robots.txt

In `src/txt.rs`, `RobotsTxtBuilder` builds a document and `build` renders it. `GroupBuilder` adds rules to one group; `done` returns to the document builder.

```rust
use rupirate::robots_txt::RobotsTxtBuilder;

let text = RobotsTxtBuilder::new()
    .group("*")
    .disallow("/admin")
    .disallow("/search")
    .allow("/search/about")
    .crawl_delay(1.5)
    .done()
    .group("Googlebot")
    .disallow("/nogooglebot/")
    .done()
    .sitemap("https://example.com/sitemap.xml")
    .build();
assert!(text.contains("Disallow: /admin"));
```

Calling `group` twice for the same agent adds to the one group, so the rendered document re-parses to the same decisions. `to_text` on a parsed document renders it back the same way: one group per agent, rules in their original order, sitemaps last.

```rust
use rupirate::robots_txt::RobotsTxt;

let robots = RobotsTxt::parse("User-agent: *\nDisallow: /admin\nCrawl-delay: 1.5\n");
let text = robots.to_text();
let reparsed = RobotsTxt::parse(&text);
assert_eq!(reparsed.crawl_delay(), Some("1.5"));
assert!(!reparsed.is_allowed("*", "/admin/page"));
```

The builder panics if a value would break the document: an empty agent, a non-finite crawl delay, or a newline or carriage return in an agent, a pattern, or a sitemap URL. A newline in a pattern would smuggle a fake directive line into the output, so it is rejected at construction instead of at render time.

## Robots meta tags

In `src/meta.rs`, `RobotsMeta::create` inspects the first robots meta tag in HTML. The tag must start with `<meta name="robots"`; single quotes, mixed case, and line breaks inside the tag work, while attributes in a different order do not match.

```rust
use rupirate::robots_txt::RobotsMeta;

let meta = RobotsMeta::create("<meta name=\"robots\" content=\"noindex, nofollow\">");
assert!(!meta.may_index());
assert!(!meta.may_follow());
assert!(meta.noindex());
assert!(meta.nofollow());
```

Only the `noindex` and `nofollow` substrings are tested. A `content="none"` tag does not expand to both, matching upstream. With no matching tag, indexing and following are both allowed.

### Agent-specific tags

As an extension beyond upstream, agent-specific tags such as `<meta name="googlebot" content="noindex">` are recorded too. The `_for` methods answer for one agent and fall back to the global `robots` tag when the agent has no tag of its own.

```rust
use rupirate::robots_txt::RobotsMeta;

let meta = RobotsMeta::create("<meta name=\"googlebot\" content=\"noindex\"><meta name=\"robots\" content=\"nofollow\">");
assert!(!meta.may_index_for("googlebot"));
assert!(meta.may_follow_for("googlebot"));
assert!(meta.may_index_for("bingbot"));
assert!(!meta.may_follow_for("bingbot"));
```

`RobotsMeta::read_from` reads the HTML from a file or URL, with the same rules as `RobotsTxt::read_from`.

## X-Robots-Tag headers

In `src/headers.rs`, `RobotsHeaders::create` parses raw header lines. `from_pairs` takes name and value pairs instead, including repeated header names.

```rust
use rupirate::robots_txt::RobotsHeaders;

let headers = RobotsHeaders::create(["X-custom: test", "X-Robots-Tag: nofollow", "X-Robots-Tag: google: noindex, nofollow"]);
assert!(headers.may_index());
assert!(!headers.may_follow());
assert!(!headers.may_index_for("google"));
assert!(!headers.may_follow_for("google"));
```

Header names and directive values are case-insensitive, while agent keys are case-sensitive: `Google` and `google` are different agents. The last header for an agent replaces earlier ones, and a specific agent's directives replace the global directives entirely, including explicit false values. `none` disables both indexing and following. Each predicate has a `_for` variant: `noindex_for`, `nofollow_for`, and `none_for`.

```rust
use rupirate::robots_txt::RobotsHeaders;

let headers = RobotsHeaders::from_pairs([("X-Robots-Tag", "nofollow"), ("X-Robots-Tag", "google: noindex")]);
assert!(!headers.may_follow());
assert!(!headers.may_index_for("google"));
assert!(headers.may_follow_for("google"));
```

`RobotsHeaders::read_from` reads the headers from an HTTP(S) URL. Local files have no headers, so reading one gives an empty set.

## Checking a page end to end

In `src/robots.rs`, `Robots` checks all three sources together. `may_index` first checks robots.txt, then reads the page and checks its meta tag and global headers. `may_follow_on` checks only the meta tag and headers, not robots.txt.

```rust
use rupirate::robots_txt::{Robots, RobotsTxt};

let txt = RobotsTxt::parse("User-agent: *\nDisallow: /admin\n");
let robots = Robots::create().with_txt(txt);
assert!(!robots.may_index("https://example.com/admin/dashboard").unwrap());
```

By default the checker discovers `/robots.txt` on each page's origin, keeping the page's scheme, host, and port, and dropping credentials, query, and fragment. `with_txt` uses an already parsed document instead, and `with_txt_from` loads one from a file or URL, allowing crawling when the load fails. `user_agent` sets the agent used for rule selection and for page HTTP requests.

```rust
use rupirate::robots_txt::Robots;

let robots = Robots::create()
    .user_agent("MyCrawler/1.0")
    .with_txt_from("https://example.com/robots.txt");
let _ = robots.may_index("https://example.com/blog/hello");
```

`may_index_for` overrides the rule-selection agent for one call. It does not change the page's HTTP User-Agent or select agent-specific response headers; use `RobotsHeaders` directly for those. A denied robots.txt short-circuits the page request, so no page fetch happens. An unreadable page returns an error, while an unreadable robots.txt is treated as empty.

HTTP methods are blocking and use a 60-second timeout. In an async application, run them on a blocking worker or parse content fetched by your own HTTP client using the individual parser types.

## Configuration

This crate has no environment variables, no config file, and no service provider. The fixed values below are the whole configuration surface:

| Setting | Value | Notes |
| --- | --- | --- |
| HTTP timeout | 60 seconds | Applies to `read_from`, `try_read_from`, and `Robots`. |
| Redirects followed | 10 | reqwest's default policy. |
| Largest source read | 500 KiB (512,000 bytes) | Files, robots.txt responses, and pages. Larger sources return `Error::TooLarge`. |
| Default User-Agent | `rupirate-robots-txt` | Sent on HTTP requests unless `Robots::user_agent` overrides it. |
| Matching | Exact agent, wildcard fallback | Use `with_partial_matches` for substring matching. |

## Limitations

- HTTP fetching does not filter private network destinations. Only fetch URLs you trust, and never pass a user supplied URL straight to `read_from`, `try_read_from`, or `Robots`.
- The `Robots` checker and the `read_from` methods are blocking. There is no async API; run them on a blocking worker if you call them from async code.
- Inline comments are stripped and unknown directives are ignored. Upstream PHP turns unknown directives into literal path rules (a `Sitemap:` line becomes a disallow pattern for the sitemap URL); this crate deliberately does not copy that quirk.
- An exact Allow rule short-circuits only against the normalized request URI. Upstream compares it against the raw input, which makes the same rule behave differently for a path and a full URL; this crate normalizes first.
- `why_disallows` reasons use literal prefix checks. A denial caused only by a wildcard pattern returns an empty reason list.
- `crawl_delay` returns the delay as written, as a string. Parse it yourself if you need seconds as a number.
- The crate has never run in a real application. Its audit was the author's own, not an independent review.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-robots-txt/LICENSE) for the full text.
