# rupirate-robots-txt

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Parsing robots.txt](#parsing-robotstxt)
  - [How groups are formed](#how-groups-are-formed)
  - [What the parser keeps](#what-the-parser-keeps)
- [Checking a URL](#checking-a-url)
  - [What counts as the URL](#what-counts-as-the-url)
  - [How a rule matches](#how-a-rule-matches)
  - [Which group governs an agent](#which-group-governs-an-agent)
- [Why a URL is denied](#why-a-url-is-denied)
- [Crawl delays](#crawl-delays)
- [Sitemaps and the Host directive](#sitemaps-and-the-host-directive)
- [Partial user-agent matches](#partial-user-agent-matches)
- [Ignoring the wildcard group](#ignoring-the-wildcard-group)
- [Loading from a file or URL](#loading-from-a-file-or-url)
  - [Strict entry points](#strict-entry-points)
- [Generating robots.txt](#generating-robotstxt)
  - [Validating caller-supplied values](#validating-caller-supplied-values)
- [Robots meta tags](#robots-meta-tags)
  - [Agent-specific tags](#agent-specific-tags)
  - [Directive tokens](#directive-tokens)
- [X-Robots-Tag headers](#x-robots-tag-headers)
- [Checking a page end to end](#checking-a-page-end-to-end)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [RobotsTxt](#robotstxt)
  - [RobotsTxtBuilder and GroupBuilder](#robotstxtbuilder-and-groupbuilder)
  - [RobotsMeta](#robotsmeta)
  - [RobotsHeaders](#robotsheaders)
  - [Robots](#robots)
  - [RobotsDirectives](#robotsdirectives)
  - [Errors](#errors)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Every crawler asks the same question before it fetches a page: does this site allow me to fetch this URL? The answer lives in three places. The site's `robots.txt` file names the paths each crawler may and may not fetch. A page's robots meta tag says whether that page may be indexed and whether its links may be followed. An `X-Robots-Tag` response header says the same for any response, including files that have no HTML. This package reads all three, generates a `robots.txt` of your own, and combines the three checks into one call when you want the whole answer.

The running example is a shop at `shop.example.com`. Its `robots.txt` keeps every crawler out of the admin area and the checkout, opens the checkout help page, gives Googlebot its own group with a crawl delay, and declares a sitemap:

```text
User-agent: *
Disallow: /admin/
Disallow: /checkout/
Allow: /checkout/help

User-agent: Googlebot
Crawl-delay: 2
Disallow: /search

Sitemap: https://shop.example.com/sitemap.xml
```

Four types do the work. `RobotsTxt` parses and checks the file. `RobotsMeta` reads a page's meta tags. `RobotsHeaders` reads response headers. `Robots` checks all three together over HTTP, discovering `/robots.txt` on the page's origin. A fifth type, `RobotsTxtBuilder`, generates a document instead of parsing one. The package has no framework dependency and no configuration: it works the same inside a Laravel Rust application, a crawler, or a build step.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["robots_txt"] }
```

Or with cargo:

```bash
cargo add rupirate --features robots_txt
```

Or install the crate directly:

```toml
[dependencies]
rupirate-robots-txt = "0.3.0"
```

```bash
cargo add rupirate-robots-txt
```

There is no service provider to register and nothing to configure. The examples in this guide use the facade path `rupirate::robots_txt::...`; with a direct install, replace that prefix with `rupirate_robots_txt::...`.

## Getting Started

Parse the shop's document and ask the questions a crawler asks:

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

    // The wildcard group closes the admin area to every crawler.
    assert!(!robots.is_allowed("*", "/admin/orders"));
    assert!(robots.is_allowed("*", "/products/42"));

    // The longer Allow rule opens one checkout page.
    assert!(robots.is_allowed("*", "/checkout/help"));
    assert!(!robots.is_allowed("*", "/checkout/pay"));

    // Googlebot has its own group. The wildcard rules do not apply
    // to it, so only its own Disallow closes a path.
    assert!(!robots.is_allowed("Googlebot", "/search?q=shoes"));
    assert!(robots.is_allowed("Googlebot", "/admin/orders"));

    // Its crawl delay, and the declared sitemap.
    assert_eq!(robots.crawl_delay_seconds_for("Googlebot"), Some(2.0));
    assert_eq!(robots.sitemaps().len(), 1);
}
```

Three habits cover most of the package. `is_allowed(agent, url)` is the everyday check, with the agent first. `check(agent, url)` answers the same question and names the deciding rule. `allows(url)` and `allows_for(url, agent)` ask with the URL first, for code that reads better that way. Everything else in this guide is detail behind those calls: how groups form, how rules match, how to load and generate documents, and how the meta tag, header, and combined checks work.

## Parsing robots.txt

`RobotsTxt::parse` takes the document text. Parsing is lenient, the way crawlers read these files in the wild: unknown directives and malformed lines are ignored, comments run from `#` to the end of the line, directive names are case-insensitive, and values are trimmed. A directive without a colon, such as `User-agent *` or `Disallow /admin`, is accepted. An empty `User-agent:` line creates no group. Paths stay case-sensitive, because URL paths are.

```rust
use rupirate::robots_txt::RobotsTxt;

fn main() {
    // Comments, odd casing, and a colon-free directive all parse.
    let robots = RobotsTxt::parse(
        "# the shop\n\
         user-agent *\n\
         DISALLOW: /admin/ # keep out\n",
    );

    assert!(!robots.is_allowed("*", "/admin/orders"));
    assert!(robots.is_allowed("*", "/Admin/orders")); // paths are case-sensitive
}
```

`RobotsTxt::new(content)` is the same parse for an owned string, and `content()` returns the unmodified source text. A byte-order mark at the start of the file does not hide the first directive.

### How groups are formed

A group is one or more consecutive `User-agent:` lines followed by the rules for those agents. An `Allow` or `Disallow` line ends the user-agent list, so the next `User-agent:` line starts a new group. A `Crawl-delay:` line does not end the list, so a `User-agent:` line after only a crawl delay extends the same group. `Sitemap:` lines belong to no group and do not end a list either.

There is at most one group per agent string. Consecutive `User-agent:` lines for different agents each get their own group with the same rules, and a repeated group for one agent replaces the earlier one instead of merging with it. Write each agent's rules once, in one place.

```rust
use rupirate::robots_txt::RobotsTxt;

fn main() {
    let robots = RobotsTxt::parse(
        "User-agent: Googlebot\n\
         User-agent: Bingbot\n\
         Disallow: /search\n",
    );

    // Both agents share the rules, each in its own group.
    assert!(!robots.is_allowed("Googlebot", "/search"));
    assert!(!robots.is_allowed("Bingbot", "/search"));
    assert_eq!(robots.agents(), ["googlebot", "bingbot"]);
}
```

### What the parser keeps

Beyond the checks, a parsed document exposes its contents as data. `agents()` lists the group names, lowercased, in document order. `groups()` returns every group as an `AgentGroup` snapshot with its rules and crawl delay, and `group_for(agent)` returns one agent's group with no wildcard fallback. `to_text()` renders the document back to robots.txt text, one group per agent, rules in their original order, sitemaps last.

```rust
use rupirate::robots_txt::RobotsTxt;

fn main() {
    let robots = RobotsTxt::parse(
        "User-agent: *\n\
         Disallow: /admin/\n\
         Allow: /admin/help\n",
    );

    let group = robots.group_for("*").expect("wildcard group");
    assert_eq!(group.rules.len(), 2);
    assert!(group.rules[0].is_disallow());
    assert!(group.rules[1].is_allow());
    assert_eq!(group.rules[1].pattern, "/admin/help");

    // Rendered back, the document keeps its rules.
    assert!(robots.to_text().contains("Allow: /admin/help"));
}
```

## Checking a URL

### What counts as the URL

The check methods accept a path such as `/search?q=x` or a full URL such as `https://shop.example.com/search?q=x`. The query string is part of the match, including an empty `?`, so `Disallow: /search?` closes search URLs with a query and leaves the bare path open. The fragment is ignored. A URL without a path is checked as `/`. Percent escapes are kept as written, with one normalization: escapes of unreserved characters are decoded on both sides, so `/%61dmin/` cannot slip past `Disallow: /admin/`, and dot segments in the path are resolved before matching.

```rust
use rupirate::robots_txt::RobotsTxt;

fn main() {
    let robots = RobotsTxt::parse("User-agent: *\nDisallow: /search?\n");

    assert!(robots.is_allowed("*", "/search"));
    assert!(!robots.is_allowed("*", "/search?q=shoes"));
    assert!(!robots.is_allowed("*", "https://shop.example.com/search?q=shoes#top"));
}
```

### How a rule matches

A rule pattern matches from the start of the path. `Disallow: /admin` closes `/admin`, `/admin/`, and `/administrator` alike; write `/admin/` when only the directory is closed. Two characters are special. `*` matches any sequence, and a trailing `$` anchors the pattern to the end of the path, so `Disallow: /*.pdf$` closes PDF files and leaves `/files/manual.pdf.html` open. An empty `Disallow:` closes nothing: it is the standard way to write "allow everything".

When several rules match, the longest pattern wins, counting bytes including `*` and `$`. On a tie, `Allow` wins. One shortcut sits above the length contest: an `Allow` rule that equals the request path exactly allows it, even against a longer `Disallow`.

```rust
use rupirate::robots_txt::RobotsTxt;

fn main() {
    let robots = RobotsTxt::parse(
        "User-agent: *\n\
         Disallow: /*.pdf$\n\
         Disallow: /files/\n\
         Allow: /files/public.pdf\n",
    );

    assert!(!robots.is_allowed("*", "/files/manual.pdf"));
    assert!(robots.is_allowed("*", "/manual.pdf.html"));
    // The exact Allow opens this one file.
    assert!(robots.is_allowed("*", "/files/public.pdf"));
}
```

### Which group governs an agent

By default, group selection is exact and case-insensitive: `googlebot` and `Googlebot` select the same group. When the agent has no group of its own, the wildcard group governs. When an agent has its own group, the wildcard group's rules do not apply to it at all, which is why Googlebot in the running example may fetch `/admin/orders`: its group closes only `/search`.

Allow and disallow selection fall back independently, with one asymmetry worth knowing. An exact group with no `Allow` entries falls back to the wildcard group's allows, so a crawler-specific group does not lose the site's deliberate openings. An exact group with no `Disallow` entries does not fall back: naming an agent and closing nothing for it opens everything the wildcard group closed.

```rust
use rupirate::robots_txt::RobotsTxt;

fn main() {
    let robots = RobotsTxt::parse(
        "User-agent: *\n\
         Disallow: /checkout/\n\
         Allow: /checkout/help\n\
         \n\
         User-agent: Googlebot\n\
         Disallow: /search\n",
    );

    // Googlebot's group has no Allow entries, so the wildcard
    // group's Allow still opens the help page for it.
    assert!(robots.is_allowed("Googlebot", "/checkout/help"));
    // Its Disallow list is its own: the checkout is open to it.
    assert!(robots.is_allowed("Googlebot", "/checkout/pay"));
}
```

## Why a URL is denied

`check` returns a `Decision`: whether the URL is allowed, the rule that decided it, and the group that rule came from. `why_disallows(url, agent)` returns `None` for an allowed path, or every governing disallow rule that matched, specific group first, each with its group name and base path. Use `check` for an audit log line and `why_disallows` when a site owner asks why their page is blocked.

```rust
use rupirate::robots_txt::{RobotsTxt, RuleKind};

fn main() {
    let robots = RobotsTxt::parse(
        "User-agent: *\n\
         Disallow: /admin/\n\
         Disallow: /admin/orders\n",
    );

    let decision = robots.check("*", "/admin/orders/42");
    assert!(!decision.allowed);
    let rule = decision.matched_rule.expect("a rule decided this");
    assert_eq!(rule.kind, RuleKind::Disallow);
    assert_eq!(rule.pattern, "/admin/orders"); // the longest match
    assert_eq!(decision.matched_group.as_deref(), Some("*"));

    let reasons = robots.why_disallows("/admin/orders/42", "*").expect("denied");
    assert_eq!(reasons.len(), 2);
    assert!(robots.why_disallows("/products/42", "*").is_none());
}
```

## Crawl delays

`crawl_delay()` returns the wildcard group's delay exactly as written, and `crawl_delay_for(agent)` does the same for one agent with wildcard fallback. The seconds forms parse and validate: `crawl_delay_seconds()` and `crawl_delay_seconds_for(agent)` return `Some(1.5)` for a declared `1.5`, and `None` when the delay is absent or not a valid non-negative number, such as `abc` or `-5`. The as-written form still returns those values, so you can see what the site declared. Crawl-delay selection is always exact with wildcard fallback; partial rule matching does not affect it.

```rust
use rupirate::robots_txt::RobotsTxt;

fn main() {
    let robots = RobotsTxt::parse(
        "User-agent: *\n\
         Crawl-delay: 10\n\
         \n\
         User-agent: Googlebot\n\
         Crawl-delay: 2\n",
    );

    assert_eq!(robots.crawl_delay(), Some("10"));
    assert_eq!(robots.crawl_delay_seconds(), Some(10.0));
    assert_eq!(robots.crawl_delay_seconds_for("Googlebot"), Some(2.0));
    // An agent without a group inherits the wildcard delay.
    assert_eq!(robots.crawl_delay_seconds_for("Bingbot"), Some(10.0));
}
```

## Sitemaps and the Host directive

`Sitemap:` lines may appear anywhere in the document. They belong to no group, do not end a user-agent list, and `sitemaps()` returns every declared URL in order. The Yandex `Host:` preferred-mirror value is available from `host()` when declared. Neither directive affects the allow checks; they are information for your crawler or your audit.

```rust
use rupirate::robots_txt::RobotsTxt;

fn main() {
    let robots = RobotsTxt::parse(
        "User-agent: *\n\
         Disallow: /admin/\n\
         Sitemap: https://shop.example.com/sitemap.xml\n\
         Sitemap: https://shop.example.com/sitemap-products.xml\n",
    );

    assert_eq!(robots.sitemaps().len(), 2);
    assert_eq!(robots.host(), None);
}
```

## Partial user-agent matches

Exact selection compares the whole agent name. Real crawler user-agent strings are longer: `Mozilla/5.0 (compatible; Googlebot/2.1; +https://www.google.com/bot.html)` contains `googlebot` without equalling it. `with_partial_matches()` combines every group whose name occurs within the supplied agent string, plus the wildcard group, so a full user-agent string selects the groups written for the crawlers it names. `exact_matches_only()` returns to the default.

```rust
use rupirate::robots_txt::RobotsTxt;

fn main() {
    let document = "User-agent: Googlebot\nDisallow: /search\n";
    let agent = "Mozilla/5.0 (compatible; Googlebot/2.1)";

    // Exact selection does not match the long string to the group.
    assert!(RobotsTxt::parse(document).is_allowed(agent, "/search"));

    // Partial matching finds the group inside the string.
    let robots = RobotsTxt::parse(document).with_partial_matches();
    assert!(!robots.is_allowed(agent, "/search"));
}
```

## Ignoring the wildcard group

`ignore_global_group()` excludes the wildcard group from rule selection and crawl delays, so only agent-specific groups govern. `include_global_group()` restores the default. This is the switch for auditing what a site says to named crawlers specifically, without the rules written for everyone.

```rust
use rupirate::robots_txt::RobotsTxt;

fn main() {
    let robots = RobotsTxt::parse(
        "User-agent: *\n\
         Disallow: /admin/\n\
         Crawl-delay: 10\n",
    )
    .ignore_global_group();

    assert!(robots.is_allowed("*", "/admin/orders"));
    assert_eq!(robots.crawl_delay_seconds(), None);
}
```

## Loading from a file or URL

`RobotsTxt::read_from(source)` reads a local file or an HTTP(S) URL and fails open: any read failure returns an empty document that allows everything, the way crawlers treat an unreachable robots.txt. `try_read_from(source)` returns the error instead. HTTP reads carry a `rupirate-robots-txt` user agent, time out after 60 seconds, follow at most ten redirects, and decode the body lossily, since pages in the wild are not always UTF-8 and the syntax scanned for is ASCII. Local files must be UTF-8. Every source is capped at `MAX_SOURCE_BYTES` (512,000 bytes, the RFC 9309 fetch guidance); a larger source is refused with `Error::TooLarge` rather than buffered or truncated.

```rust
use rupirate::robots_txt::{Error, RobotsTxt};

fn load_shop_rules() -> Result<RobotsTxt, Error> {
    RobotsTxt::try_read_from_url("https://shop.example.com/robots.txt")
}

fn load_local_rules() -> RobotsTxt {
    // Fails open: a missing file allows everything.
    RobotsTxt::read_from("robots.txt")
}
```

### Strict entry points

`try_read_from` accepts either kind of source, which is a hole when the source comes from a caller you do not fully trust: a path such as `/etc/passwd` would be read as a local file. The strict variants refuse the other kind. `try_read_from_url` accepts only HTTP(S) URLs, and `try_read_from_file` accepts only local files; each returns `Error::UnsupportedScheme` for the wrong kind.

**Warning:** Fetched URLs are not filtered for private network destinations. Only fetch URLs you trust, and put your own allow-list in front of any endpoint that fetches a caller-supplied URL.

## Generating robots.txt

`RobotsTxt::builder()` builds a document group by group. `group(agent)` starts a group, `disallow` and `allow` add rules, `crawl_delay` sets the delay, and `group` again starts the next group without returning to the document builder. `done()` returns to the document builder for `sitemap` and `host`, `build()` renders the text, and `build_document()` finishes as a parsed `RobotsTxt` ready to check against. Calling `group` twice for the same agent adds to the one group.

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

    // The generated document parses and checks as written.
    let robots = RobotsTxt::parse(&text);
    assert!(!robots.is_allowed("*", "/admin/orders"));
    assert!(robots.is_allowed("*", "/checkout/help"));
    assert_eq!(robots.crawl_delay_seconds_for("Googlebot"), Some(2.0));
}
```

### Validating caller-supplied values

The plain builder methods panic on an invalid value, which suits literals in source code. The `try_` variants return a `BuildError` instead, for values that come from a caller or a database. Validation is injection defence as much as tidiness: a `#` starts a comment on re-parse and a newline smuggles in a whole fake directive, so both are rejected in every value. Agent names must be product tokens (letters, digits, `-`, `_`, `.`) or the single `*`. Patterns must start with `/` or `*`, with an empty `Disallow` as the one exception meaning allow everything. Sitemaps must be absolute HTTP(S) URLs, the host a bare host name, and crawl delays finite and non-negative.

```rust
use rupirate::robots_txt::{BuildError, RobotsTxt};

fn render(agent: &str, pattern: &str) -> Result<String, BuildError> {
    Ok(RobotsTxt::builder()
        .try_group(agent)?
        .try_disallow(pattern)?
        .build())
}

fn main() {
    assert!(render("*", "/admin/").is_ok());
    // A newline would smuggle a second directive into the document.
    assert!(render("*", "/admin/\nAllow: /").is_err());
    assert!(render("not an agent", "/admin/").is_err());
}
```

## Robots meta tags

`RobotsMeta::parse(html)` reads a page's robots meta tags. Attributes may appear in any order, quoted or unquoted, in any case. Tags inside HTML comments and raw-text elements such as `<script>` and `<title>` are ignored, because a meta string inside a script is text, not a directive. Standard meta names such as `viewport` and `description` are never treated as crawler agents. `RobotsMeta::read_from(source)` and `read_from_url(source)` fetch a page first; the strict URL form refuses local paths.

```rust
use rupirate::robots_txt::RobotsMeta;

fn main() {
    let page = "<html><head>\
        <meta name=\"robots\" content=\"noindex, follow\">\
        </head><body>Order 42</body></html>";
    let meta = RobotsMeta::parse(page);

    assert!(!meta.may_index());
    assert!(meta.may_follow());
    assert!(meta.noindex());
    assert!(!meta.nofollow());
}
```

### Agent-specific tags

A tag named for one crawler, such as `<meta name="googlebot" content="noindex">`, is recorded alongside the global `robots` tag. The `_for` methods answer for one agent and fall back to the global tag when the agent has none of its own. Repeated tags for one name merge most-restrictive-wins, so a second tag cannot quietly undo a `noindex`. `agents()` lists the names present, and `directives()` and `directives_for(agent)` return the full directive set.

```rust
use rupirate::robots_txt::RobotsMeta;

fn main() {
    let page = "<meta name=\"robots\" content=\"index, follow\">\
                <meta name=\"googlebot\" content=\"noindex\">";
    let meta = RobotsMeta::parse(page);

    assert!(meta.may_index());
    assert!(!meta.may_index_for("Googlebot"));
    assert!(meta.may_index_for("Bingbot")); // falls back to the global tag
}
```

### Directive tokens

Directives are tokenized exactly. `noindexfoo` is not `noindex`, and `none` means both `noindex` and `nofollow`. Parameterized directives keep their parameter: `max-snippet:5` is one token, `has("max-snippet")` finds it, and `parameter("max-snippet")` returns `Some("5")`. The full set is a `RobotsDirectives` value with `noindex`, `nofollow`, and `none` flags plus every token, lowercased and deduplicated, in order.

```rust
use rupirate::robots_txt::RobotsMeta;

fn main() {
    let meta = RobotsMeta::parse(
        "<meta name=\"robots\" content=\"noarchive, max-snippet:5\">",
    );
    let directives = meta.directives();

    assert!(directives.may_index());
    assert!(directives.has("noarchive"));
    assert_eq!(directives.parameter("max-snippet"), Some("5"));
}
```

## X-Robots-Tag headers

`RobotsHeaders::parse` takes raw header lines and ignores lines for other headers; the name must match exactly, so `X-Robots-Tag-Extra` is a different header. `from_pairs` takes name and value pairs, including repeated names, which is the shape most HTTP clients hand you. An agent prefix scopes a header to one crawler: `X-Robots-Tag: googlebot: noindex`. Repeated headers merge most-restrictive-wins instead of the last one replacing an earlier `noindex`, and parameterized directives such as `max-snippet:5` and `unavailable_after: <date>` do not swallow the directives before them. `RobotsHeaders::read_from(url)` fetches a URL and reads its headers; local files have no headers and are refused.

```rust
use rupirate::robots_txt::RobotsHeaders;

fn main() {
    let headers = RobotsHeaders::from_pairs([
        ("Content-Type", "application/pdf"),
        ("X-Robots-Tag", "noindex"),
        ("X-Robots-Tag", "googlebot: nofollow"),
    ]);

    assert!(!headers.may_index());
    assert!(headers.may_follow());
    // Googlebot's own header set replaces the global one for it.
    assert!(headers.may_index_for("Googlebot"));
    assert!(!headers.may_follow_for("Googlebot"));
}
```

**Note:** An agent-specific header set replaces the global set for that agent rather than merging with it, matching how the header is specified. The meta tag `_for` methods fall back the same way.

## Checking a page end to end

`Robots` combines the three checks. `may_index(url)` discovers `/robots.txt` on the page's origin, with the page's credentials stripped from the discovery URL. A robots.txt denial answers `false` without fetching the page. Otherwise the page is fetched and its meta tag and headers decide. An unreadable robots.txt is treated as empty; an unreadable page is an error. `may_follow_on(url)` checks only the meta tag and headers, since robots.txt governs fetching, not link following. The `_for` variants check for one agent while the page request keeps the configured user agent.

```rust
use rupirate::robots_txt::{Error, Robots};
use std::time::Duration;

fn audit() -> Result<(), Error> {
    let checker = Robots::new()
        .user_agent("ShopAuditBot")
        .timeout(Duration::from_secs(15));

    let indexable = checker.may_index("https://shop.example.com/products/42")?;
    let followable = checker.may_follow_on("https://shop.example.com/products/42")?;
    println!("indexable: {indexable}, followable: {followable}");
    Ok(())
}
```

When you already hold the document, `with_txt(robots)` skips discovery, and `with_txt_from(source)` reads it from a file or URL, failing open on a bad read. By default only HTTP(S) page URLs are accepted, so a caller-supplied path cannot turn the checker into a local-file reader. `allow_local_files(true)` opts in for tests and offline checks; a local page has no origin to discover robots.txt on, so its meta tag and headers decide. The configured user agent is used for group selection, agent-specific tags and headers, and the page HTTP request; without one, checks use `*` and requests carry `rupirate-robots-txt`. A user agent with control characters is refused with `Error::InvalidUserAgent` rather than sent.

The checker is blocking, with a 60 second timeout by default. In an async application, run it on a blocking worker, or fetch with your own client and use the three parsers directly.

## Configuration

There is no configuration file and no environment variables. The settings are code:

| Setting | Where | Default |
|---|---|---|
| HTTP timeout | `Robots::timeout(Duration)` | 60 seconds |
| User agent | `Robots::user_agent(...)` | `*` for checks, `rupirate-robots-txt` for requests |
| Local file pages | `Robots::allow_local_files(bool)` | Off |
| Source size cap | `MAX_SOURCE_BYTES` | 512,000 bytes |
| Group matching | `with_partial_matches()` / `exact_matches_only()` | Exact |
| Wildcard group | `ignore_global_group()` / `include_global_group()` | Included |

## API Reference

### RobotsTxt

| Method | Purpose |
|---|---|
| `parse(text)` / `new(content)` | Parse document text |
| `read_from(source)` | Read a file or URL, failing open |
| `try_read_from(source)` | Read a file or URL, returning errors |
| `try_read_from_url(source)` | Read only an HTTP(S) URL |
| `try_read_from_file(source)` | Read only a local file |
| `builder()` | Start generating a document |
| `content()` | The unmodified source text |
| `is_allowed(agent, url)` / `is_disallowed(agent, url)` | The everyday check |
| `allows(url)` / `allows_for(url, agent)` | The same check, URL first |
| `check(agent, url)` | The check with the deciding rule and group |
| `why_disallows(url, agent)` | Every governing disallow that matched |
| `crawl_delay()` / `crawl_delay_for(agent)` | The delay as written |
| `crawl_delay_seconds()` / `crawl_delay_seconds_for(agent)` | The delay as validated seconds |
| `sitemaps()` | Every declared sitemap URL |
| `host()` | The `Host:` mirror value |
| `agents()` / `groups()` / `group_for(agent)` | The document as data |
| `to_text()` | Render back to robots.txt text |
| `with_partial_matches()` / `exact_matches_only()` | Group matching mode |
| `ignore_global_group()` / `include_global_group()` | Wildcard group participation |

### RobotsTxtBuilder and GroupBuilder

| Method | Purpose |
|---|---|
| `group(agent)` / `try_group(agent)` | Start a rule group |
| `disallow(pattern)` / `try_disallow(pattern)` | Add a `Disallow` rule |
| `allow(pattern)` / `try_allow(pattern)` | Add an `Allow` rule |
| `crawl_delay(seconds)` / `try_crawl_delay(seconds)` | Set the group's delay |
| `sitemap(url)` / `try_sitemap(url)` | Declare a sitemap |
| `host(host)` / `try_host(host)` | Set the `Host:` mirror |
| `done()` | Return to the document builder |
| `build()` / `build_document()` | Render text, or finish as `RobotsTxt` |

The plain methods panic on invalid values; the `try_` methods return `BuildError`.

### RobotsMeta

| Method | Purpose |
|---|---|
| `parse(html)` | Read meta tags from HTML |
| `read_from(source)` / `read_from_url(source)` | Fetch a page, then parse |
| `may_index()` / `may_follow()` | Global tag answers |
| `may_index_for(agent)` / `may_follow_for(agent)` | One agent's answers |
| `noindex()` / `nofollow()` and `_for` variants | Directive presence |
| `directives()` / `directives_for(agent)` | The full directive set |
| `agents()` | Tag names present |

### RobotsHeaders

| Method | Purpose |
|---|---|
| `parse(lines)` | Parse raw header lines |
| `from_pairs(pairs)` | Parse name and value pairs |
| `read_from(url)` | Fetch a URL and read its headers |
| `may_index()` / `may_follow()` | Global header answers |
| `may_index_for(agent)` / `may_follow_for(agent)` | One agent's answers |
| `noindex()` / `nofollow()` / `none()` and `_for` variants | Directive presence |
| `directives()` / `directives_for(agent)` | The full directive set |
| `agents()` | Agent keys present |

### Robots

| Method | Purpose |
|---|---|
| `new()` | A checker that discovers `/robots.txt` per page |
| `user_agent(agent)` | Agent for selection, tags, headers, and requests |
| `with_txt(robots)` / `with_txt_from(source)` | Supply the document instead of discovering it |
| `allow_local_files(bool)` | Accept local paths as page sources |
| `timeout(duration)` | HTTP timeout, 60 seconds by default |
| `may_index(url)` / `may_index_for(url, agent)` | robots.txt, meta tag, and headers together |
| `may_follow_on(url)` / `may_follow_on_for(url, agent)` | Meta tag and headers only |

### RobotsDirectives

| Member | Purpose |
|---|---|
| `noindex` / `nofollow` / `none` | Directive flags |
| `tokens` | Every token, lowercased, in order |
| `parse(value)` | Tokenize a directive list |
| `merge(other)` | Combine sets, most restrictive wins |
| `may_index()` / `may_follow()` | The two answers |
| `has(name)` | Directive presence, parameterized included |
| `parameter(name)` | A directive's parameter, such as `5` in `max-snippet:5` |

### Errors

| Error | Meaning |
|---|---|
| `Error::Io` | A local file could not be read, or was not valid UTF-8 |
| `Error::Http` | An HTTP request failed, including non-success statuses |
| `Error::Url` | A page URL used for discovery was invalid |
| `Error::TooLarge { limit }` | The source exceeds `MAX_SOURCE_BYTES` |
| `Error::UnsupportedScheme(source)` | A strict entry point got the wrong kind of source |
| `Error::InvalidUserAgent` | The configured user agent cannot be sent as a header |
| `BuildError::InvalidValue` | Empty, whitespace-edged, or injection-carrying builder value |
| `BuildError::InvalidAgent` | Agent name is not a product token or `*` |
| `BuildError::InvalidPattern` | Pattern does not start with `/` or `*` |
| `BuildError::InvalidSitemap` | Sitemap is not an absolute HTTP(S) URL |
| `BuildError::InvalidCrawlDelay` | Delay is negative or not finite |

## Limitations

- HTTP fetching is blocking, with no async client. Parse content fetched by your own client when you need async.
- Fetched URLs are not filtered for private network destinations. Only fetch URLs you trust, and use the strict URL entry points for caller-supplied sources so a path cannot become a local file read.
- One group per agent string: a repeated group replaces the earlier one instead of merging with it.
- Sources over 512,000 bytes are refused rather than truncated.
- The checker answers for indexing and link following. It does not schedule crawls, honour crawl delays for you, or fetch sitemaps.
- Live fetching is exercised against local files and error paths in the test suite; behaviour against any particular site's server is the server's to decide.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-robots-txt/LICENSE).
